//! The groups of a text list (Batocera's `groupBy` and `sortBy`, upstream
//! 01b525d3): the entries ordered by group ([`list_grouping`]), a header a
//! row tall above each group. Batocera's layout only.
//!
//! The list keeps the rows it shows in the order it shows them; `source`
//! remembers the order they were added in, which letters, random game and
//! the system view go by. A list with a single group shows no header.
//!
//! Cost: one or two properties read per entry when the list is filled, two
//! binary searches per frame; the headers in view and those a box away
//! exist.

use std::ops::Range;

use super::{
    ComponentRef, GuiComponent, GuiComponentBase, IListComponent, Rc, TextListComponent, ThemeData,
    ThemeElement, Transform, Vec2, max, theme_ext, theme_flags,
};
use crate::core::components::list_grouping::{self, EntryValue, GroupBinding, ListGrouping};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::renderer;
use crate::core::resources::font::Alignment;

/// Reads what an entry is grouped or sorted by.
pub type EntryReader<T> = fn(&T, &EntryValue) -> String;

/// `struct TextListGroup`: consecutive entries with the same value.
struct Group {
    label: String,
    count: i32,
    /// The top of the header, without the camera.
    y: f32,
    /// The header, made when it is first drawn.
    header: Option<ComponentRef>,
}

/// The grouped or sorted entries of a list.
pub(super) struct ListGroups {
    asked: ListGrouping,
    theme: Rc<ThemeData>,
    view: String,
    template: Option<ThemeElement>,

    /// The rank of each entry among the added ones, in the order shown;
    /// entries added since follow.
    source: Vec<u32>,
    /// The entries changed: order and lay them out again.
    dirty: bool,
    /// The row height they were laid out with.
    row_height: f32,
    groups: Vec<Group>,
    /// The top of each row, empty without headers.
    row_top: Vec<f32>,
    /// `mGroupedHeight`.
    height: f32,
    /// The groups that may have a header made.
    headers: Range<usize>,
}

impl ListGroups {
    pub(super) fn from_theme(
        theme: &Rc<ThemeData>,
        view: &str,
        elem: &ThemeElement,
    ) -> Option<Box<Self>> {
        let asked = ListGrouping::from_element(elem, renderer::get_screen_height() as f32);
        if asked.group_by.is_none() && asked.sort_by.is_empty() {
            return None;
        }
        Some(Box::new(Self {
            asked,
            theme: theme.clone(),
            view: view.to_owned(),
            template: elem.group_template().cloned(),
            source: Vec::new(),
            dirty: true,
            row_height: 0.0,
            groups: Vec::new(),
            row_top: Vec::new(),
            height: 0.0,
            headers: 0..0,
        }))
    }

    /// Whether the rows are shown under headers.
    pub(super) fn grouped(&self) -> bool {
        !self.row_top.is_empty()
    }

    /// The top of row `i` (an entry just added has none yet: the end).
    pub(super) fn row_top(&self, i: usize) -> f32 {
        self.row_top.get(i).copied().unwrap_or(self.height)
    }

    /// The list is emptied.
    pub(super) fn clear(&mut self) {
        self.source.clear();
        self.dirty = true;
        self.forget_rows();
    }

    /// Entry `index` is removed.
    pub(super) fn remove(&mut self, index: usize) {
        if index < self.source.len() {
            self.source.remove(index);
        }
        self.dirty = true;
    }

    fn forget_rows(&mut self) {
        self.groups.clear();
        self.row_top.clear();
        self.height = 0.0;
        self.headers = 0..0;
    }

    /// The headers' height: a row's unless the theme says otherwise.
    fn header_height(&self) -> f32 {
        if self.asked.header_height > 0.0 {
            self.asked.header_height
        } else {
            self.row_height
        }
    }

    /// The entries added since the last call are the last ones.
    fn number_entries(&mut self, count: usize) {
        let next = self.source.iter().max().map_or(0, |m| m + 1);
        let added = count.saturating_sub(self.source.len());
        self.source.extend((next..).take(added));
    }

    /// `ensureLayout`: `keys`: the group of each entry, in the order shown.
    fn lay_out(&mut self, keys: Vec<String>, row_height: f32) {
        self.row_height = row_height;
        self.forget_rows();
        let header = self.header_height();
        let mut y = 0.0;
        for key in keys {
            if self.groups.last().is_none_or(|g| g.label != key) {
                if !self.groups.is_empty() {
                    y += self.asked.spacing;
                }
                self.groups.push(Group {
                    label: key,
                    count: 0,
                    y,
                    header: None,
                });
                y += header;
            }
            if let Some(g) = self.groups.last_mut() {
                g.count += 1;
            }
            self.row_top.push(y);
            y += row_height;
        }
        self.height = y;
        if self.groups.len() <= 1 {
            self.forget_rows();
        }
    }

    /// The groups whose header is between `top` and `bottom`.
    fn headers_between(&self, top: f32, bottom: f32) -> Range<usize> {
        let height = self.header_height();
        let start = self.groups.partition_point(|g| g.y + height < top);
        let end = self.groups.partition_point(|g| g.y <= bottom);
        start..end.max(start)
    }

    /// `ensureGroupComponent`: the header of group `i`, an instance of the
    /// `<groupTemplate>`, or a text themed by `listgroup`.
    fn new_header(&self, i: usize, width: f32, font: &Rc<super::Font>, color: u32) -> ComponentRef {
        let group = &self.groups[i];
        let size = Vec2::new(width, self.header_height());
        let template = self
            .template
            .as_ref()
            .and_then(|t| theme_ext::instantiate_template(&self.theme, t, size));
        if let Some(header) = template {
            let binding = GroupBinding {
                label: &group.label,
                count: group.count,
            };
            theme_ext::update_bindings(&header, &binding);
            return header;
        }
        let mut text = TextComponent::new();
        text.set_font(Some(font.clone()));
        text.set_color(color);
        text.set_vertical_alignment(Alignment::Center);
        let properties = theme_flags::ALL & !(theme_flags::POSITION | theme_flags::SIZE);
        text.apply_theme(&self.theme, &self.view, "listgroup", properties);
        text.set_size(size.x, size.y);
        text.set_text(&group.label);
        gui_component::make(text)
    }
}

impl<T: 'static> TextListComponent<T> {
    /// Sets what reads the values `groupBy` and `sortBy` ask for (without
    /// it the entries stay as added).
    pub fn set_entry_reader(&mut self, reader: Option<EntryReader<T>>) {
        self.entry_reader = reader;
        if let Some(g) = self.groups_mut() {
            g.dirty = true;
        }
    }

    fn groups(&self) -> Option<&ListGroups> {
        self.bato.as_ref()?.groups.as_deref()
    }

    fn groups_mut(&mut self) -> Option<&mut ListGroups> {
        self.bato.as_mut()?.groups.as_deref_mut()
    }

    /// Replaces the groups (a theme applied); without some, the entries get
    /// back to the order they were added in.
    pub(super) fn set_groups(&mut self, mut groups: Option<Box<ListGroups>>) {
        let old = self.bato.as_mut().and_then(|b| b.groups.take());
        let source = old.map_or(Vec::new(), |old| old.source);
        if let Some(groups) = &mut groups {
            groups.source = source;
        } else if !source.is_sorted() {
            // (entries added since are the last ones)
            let mut order: Vec<usize> = (0..self.list.entries.len()).collect();
            order.sort_by_key(|&i| source.get(i).copied().unwrap_or(u32::MAX));
            self.reorder(&order);
        }
        if groups.is_some() || self.bato.is_some() {
            self.bato.get_or_insert_with(Default::default).groups = groups;
        }
    }

    /// `order`: the current index of each entry in the new order. The
    /// cursor follows its entry.
    fn reorder(&mut self, order: &[usize]) {
        let mut old: Vec<_> = std::mem::take(&mut self.list.entries)
            .into_iter()
            .map(Some)
            .collect();
        self.list.entries = order.iter().filter_map(|&i| old[i].take()).collect();
        let cursor = usize::try_from(self.list.cursor).ok();
        if let Some(cursor) = order.iter().position(|i| Some(*i) == cursor) {
            self.list.cursor = row_index(cursor);
        }
        if let Some(b) = &mut self.bato {
            b.forget_entries();
            b.hot_row = -1;
            b.camera_override = None;
        }
    }

    /// `ensureLayout`: orders and lays out the entries when they, or the
    /// rows' height, changed.
    pub(super) fn arrange(&mut self) {
        if self.groups().is_none() {
            return;
        }
        let row_height = self.batocera_row_height();
        let count = self.list.entries.len();
        let Some(g) = self.groups() else {
            return;
        };
        if !g.dirty && g.source.len() == count && g.row_height.to_bits() == row_height.to_bits() {
            return;
        }
        let mut keys: Vec<String> = Vec::new();
        let mut sort_values: Vec<String> = Vec::new();
        if let Some(read) = self.entry_reader.filter(|_| self.batocera) {
            let entries = &self.list.entries;
            if let Some(by) = &g.asked.group_by {
                keys.extend(entries.iter().map(|e| read(&e.object, by)));
            }
            if !g.asked.sort_by.is_empty() {
                let by = EntryValue::Property(g.asked.sort_by.clone());
                sort_values.extend(entries.iter().map(|e| read(&e.object, &by)));
            }
        }
        let Some(g) = self.groups_mut() else {
            return;
        };
        g.dirty = false;
        g.number_entries(count);
        let order = list_grouping::arrange(&keys, &sort_values, &g.source, &g.asked.rules);
        let moved = !order.is_sorted();
        if moved {
            g.source = order.iter().map(|&i| g.source[i]).collect();
            if !keys.is_empty() {
                keys = order
                    .iter()
                    .map(|&i| std::mem::take(&mut keys[i]))
                    .collect();
            }
        }
        g.lay_out(keys, row_height);
        if moved {
            self.reorder(&order);
        }
    }

    /// Whether the rows are shown under headers.
    pub(super) fn grouped(&self) -> bool {
        self.groups().is_some_and(ListGroups::grouped)
    }

    /// `getRowTop`: the top of row `i`, without the camera.
    pub(super) fn row_top(&self, i: i32, row_height: f32) -> f32 {
        match self.groups() {
            Some(g) if g.grouped() => g.row_top(usize::try_from(i).unwrap_or(0)),
            _ => row_height * i as f32,
        }
    }

    /// `getTotalRowHeight`.
    pub(super) fn total_height(&self, row_height: f32) -> f32 {
        match self.groups() {
            Some(g) if g.grouped() => g.height,
            _ => self.row_top(self.size(), row_height),
        }
    }

    /// The first row to draw with the rows scrolled by `camera`: the last
    /// one that starts at or above it.
    pub(super) fn first_row_at(&self, camera: f32, row_height: f32) -> i32 {
        match self.groups() {
            Some(g) if g.grouped() => {
                let above = g.row_top.partition_point(|top| *top <= camera);
                row_index(above.saturating_sub(1))
            }
            _ => (camera / row_height) as i32,
        }
    }

    /// The objects in the order they were added in (`getObjects`), the one
    /// the list was sorted in: the groups only change the display.
    #[must_use]
    pub fn objects_in_source_order(&self) -> Vec<&T> {
        let mut entries: Vec<_> = self.list.entries.iter().enumerate().collect();
        if let Some(g) = self.groups() {
            entries.sort_by_key(|(i, _)| g.source.get(*i).copied().unwrap_or(u32::MAX));
        }
        entries.into_iter().map(|(_, e)| &e.object).collect()
    }

    /// The cursor's entry in the order they were added in
    /// (`getCursorIndex`).
    #[must_use]
    pub fn source_cursor(&self) -> i32 {
        let cursor = self.list.cursor;
        let source = self.groups().map_or(&[][..], |g| &g.source);
        let index = usize::try_from(cursor).ok();
        match index.and_then(|i| source.get(i)) {
            Some(rank) => row_index(source.iter().filter(|r| *r < rank).count()),
            None => cursor,
        }
    }

    /// The headers made so far.
    pub(super) fn group_headers(&self) -> impl Iterator<Item = &ComponentRef> {
        self.groups()
            .into_iter()
            .flat_map(|g| &g.groups[g.headers.clone()])
            .filter_map(|g| g.header.as_ref())
    }

    /// `onShow` / `onHide` of the headers.
    pub(super) fn show_group_headers(&self, show: bool) {
        for header in self.group_headers() {
            let mut header = header.borrow_mut();
            if show {
                header.on_show();
            } else {
                header.on_hide();
            }
        }
    }

    /// The headers in the box, the rows scrolled by `camera`; those more
    /// than a box away are dropped.
    pub(super) fn render_group_headers(&mut self, trans: &Transform, camera: f32, row_height: f32) {
        if !self.grouped() {
            return;
        }
        let size = GuiComponentBase::size(&self.base);
        let (opacity, showing) = (self.base.opacity, self.showing);
        let (font, color) = (self.font.clone(), self.colors[1]);
        let Some(g) = self.groups_mut() else {
            return;
        };
        let margin = max(size.y, row_height);
        let keep = g.headers_between(camera - margin, camera + size.y + margin);
        for i in std::mem::replace(&mut g.headers, keep.clone()) {
            if !keep.contains(&i) {
                g.groups[i].header = None;
            }
        }
        for i in g.headers_between(camera, camera + size.y) {
            let header = if let Some(header) = &g.groups[i].header {
                header.clone()
            } else {
                let header = g.new_header(i, size.x, &font, color);
                header.borrow_mut().set_opacity(opacity);
                if showing {
                    header.borrow_mut().on_show();
                }
                g.groups[i].header = Some(header.clone());
                header
            };
            let mut header = header.borrow_mut();
            header.set_position(0.0, g.groups[i].y - camera, 0.0);
            header.render(trans);
        }
    }
}

/// A row as the lists count them (`int`).
fn row_index(row: usize) -> i32 {
    i32::try_from(row).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::core::components::list_grouping::EntryValue;
    use crate::core::components::test_util::{self, Recorder};

    type List = TextListComponent<&'static str>;

    /// `name|group|value`; the group in capitals for a `groupBy` that is a
    /// binding.
    fn read(entry: &&'static str, of: &EntryValue) -> String {
        let mut parts = entry.split('|').skip(1);
        match of {
            EntryValue::Property(p) if p == "group" => parts.next().unwrap().to_owned(),
            EntryValue::Property(p) if p == "value" => parts.nth(1).unwrap().to_owned(),
            EntryValue::Property(p) => panic!("{p}"),
            EntryValue::Bound(_) => parts.next().unwrap().to_uppercase(),
        }
    }

    /// Two groups of 3 and 2 entries, added mixed.
    const GAMES: [&str; 5] = ["a1|a|3", "b1|b|2", "a2|a|10", "b2|b|1", "a3|a|"];

    fn apply(l: &mut List, props: &str) {
        crate::core::components::register_theme_extras();
        // a box of 1000 x 200, 2 rows of 100
        let theme = test_util::theme_batocera(&format!(
            "<view name=\"basic\"><textlist name=\"gamelist\"><pos>0 0</pos>\
             <size>1 0.2</size><lines>2</lines>{props}</textlist></view>"
        ));
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
    }

    fn list(props: &str) -> List {
        let mut l = List::new();
        l.set_entry_reader(Some(read));
        for game in GAMES {
            l.add(game.split('|').next().unwrap(), game, 0);
        }
        apply(&mut l, props);
        l.render(&Transform::IDENTITY);
        l
    }

    fn names(l: &List) -> Vec<&str> {
        l.entries().iter().map(|e| e.name.as_str()).collect()
    }

    /// The top of each row, the headers' names and tops.
    fn rows(l: &List) -> Vec<f32> {
        (0..l.size()).map(|i| l.row_top(i, 100.0)).collect()
    }

    fn headers(l: &List) -> Vec<(String, f32)> {
        l.group_headers()
            .map(|h| {
                let h = h.borrow();
                (h.get_value(), h.get_position().y)
            })
            .collect()
    }

    const GROUPS: &str = "<groupBy>group</groupBy><groupHeight>40</groupHeight>\
                          <groupSpacing>10</groupSpacing>";

    #[test]
    fn groups_order_the_rows_under_headers() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1000, 1000);
        let mut l = list(GROUPS);
        assert_eq!(names(&l), ["a1", "a2", "a3", "b1", "b2"]);
        // a header of 40, 3 rows; a spacing and a header; 2 rows
        assert_eq!(rows(&l), [40.0, 140.0, 240.0, 390.0, 490.0]);
        assert_eq!(l.total_height(100.0), 590.0);
        assert_eq!(headers(&l), [("a".to_owned(), 0.0)]);
        assert_eq!(
            l.objects_in_source_order(),
            GAMES.iter().collect::<Vec<_>>()
        );

        // the first row of a group is centered, its header above it
        assert!(l.set_cursor(&GAMES[1]));
        assert_eq!((l.cursor(), l.source_cursor()), (3, 1));
        l.render(&Transform::IDENTITY);
        assert_eq!(l.camera_offset(100.0), 340.0);
        assert_eq!(l.first_row_at(340.0, 100.0), 2);
        assert!(headers(&l).contains(&("b".to_owned(), 10.0)));

        // the pointer finds the rows between the headers
        let hit = |l: &mut List, y: i32| {
            let mut hits = crate::core::mouse::HitTest::default();
            l.hit_test(500, y, &Transform::IDENTITY, &mut hits);
            l.hot_row()
        };
        assert_eq!(hit(&mut l, 5), -1);
        assert_eq!(hit(&mut l, 60), 3);
        assert_eq!(hit(&mut l, 160), 4);

        // without groups: the order they were added in, the cursor kept
        apply(&mut l, "");
        assert_eq!(names(&l), ["a1", "b1", "a2", "b2", "a3"]);
        assert_eq!((l.cursor(), l.grouped()), (1, false));
        assert_eq!(rows(&l), [0.0, 100.0, 200.0, 300.0, 400.0]);
    }

    #[test]
    fn the_layout_follows_the_entries() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1000, 1000);
        let mut l = list(&format!("{GROUPS}<sortBy>value</sortBy>"));
        // numbers as numbers, the missing one last
        assert_eq!(names(&l), ["a1", "a2", "a3", "b2", "b1"]);

        assert!(l.remove(&GAMES[0]));
        l.add("c1", "c1|A|1", 0);
        l.update(10);
        // ("A" and "a" are two groups)
        assert_eq!(names(&l), ["c1", "a2", "a3", "b2", "b1"]);
        assert_eq!(rows(&l), [40.0, 190.0, 290.0, 440.0, 540.0]);
        assert_eq!(
            l.objects_in_source_order(),
            [&GAMES[1], &GAMES[2], &GAMES[3], &GAMES[4], &"c1|A|1"]
        );

        // a single group has no header
        l.clear();
        l.add("a2", GAMES[2], 0);
        l.add("a1", GAMES[0], 0);
        l.render(&Transform::IDENTITY);
        assert_eq!(names(&l), ["a1", "a2"]);
        assert!(!l.grouped());
        assert_eq!(l.group_headers().count(), 0);
    }

    #[test]
    fn sort_alone_and_the_headers_of_a_theme() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1000, 1000);
        let l = list("<sortBy>value</sortBy><sortDescending>true</sortDescending>");
        assert_eq!(names(&l), ["a2", "a1", "b1", "b2", "a3"]);
        assert!(!l.grouped());

        // a binding, a pinned group, a template, headers a row tall
        let l = list(
            "<groupBy>{game:x}</groupBy><groupsAtStart>b;none</groupsAtStart>\
             <groupTemplate><text name=\"t\"><text>{group:name} ({group:count})</text>\
             </text></groupTemplate>",
        );
        assert_eq!(names(&l), ["b1", "b2", "a1", "a2", "a3"]);
        assert_eq!(rows(&l), [100.0, 200.0, 400.0, 500.0, 600.0]);
        // (the rows follow the cursor, on a1)
        let header = l.group_headers().next().unwrap().borrow();
        let title = theme_ext::as_themed_ref(&*header)
            .and_then(|t| t.theme_ext())
            .map(|e| e.children[0].borrow().get_value());
        assert_eq!(title.as_deref(), Some("A (3)"));
    }

    #[test]
    fn headers_far_from_the_box_are_dropped() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1000, 1000);
        let mut l = list("<groupBy>group</groupBy>");
        l.clear();
        for i in 0..26_u8 {
            let name = char::from(b'a' + i);
            let entry: &'static str = Box::leak(format!("{name}|{name}|").into_boxed_str());
            l.add(&name.to_string(), entry, 0);
        }
        l.on_show();
        for _ in 0..25 {
            l.list_input(1);
            l.stop_scrolling(false);
            l.render(&Transform::IDENTITY);
            assert!(l.group_headers().count() <= 5);
        }
        assert_eq!(l.cursor(), 25);
        assert_eq!(headers(&l).last().unwrap().0, "z");
    }
}
