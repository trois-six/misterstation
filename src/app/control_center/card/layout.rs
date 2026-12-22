//! The places of the card's elements.

// (x, y, w and h)
#![allow(clippy::many_single_char_names)]

use std::collections::HashMap;

use super::Focus;
use super::GuiControlCenter;
use crate::app::control_center::model::{Item, ItemId, Kind, Model};
use crate::core::gui_component::GuiComponent;
use crate::core::renderer::Rect;

/// Where an element is, from the top of its tab.
#[derive(Debug, Clone, Copy, Default)]
pub struct Place {
    pub rect: Rect,
    /// The line up and down go through; `None`: not reached.
    pub row: Option<i32>,
    /// A button alone on its line, drawn as one.
    pub as_row: bool,
}

/// What is shown and where; built again when a value makes something
/// appear or go.
#[derive(Debug, Default)]
pub struct Layout {
    pub card: Rect,
    /// The visible tabs, and the places of their names (set when drawn).
    pub tabs: Vec<usize>,
    pub tab_rects: Vec<Rect>,
    /// The elements of the tab.
    pub shown: Vec<ItemId>,
    pub places: HashMap<ItemId, Place>,
    /// The ones that can be selected, and the buttons of the header.
    pub reachable: Vec<ItemId>,
    pub header_buttons: Vec<ItemId>,
    pub title_h: f32,
    /// The title and the tabs.
    pub tabs_h: f32,
    pub header_h: f32,
    pub footer_h: f32,
    pub help_h: f32,
    pub handle_h: f32,
    pub content_h: f32,
    /// The slider names' width.
    pub label_w: f32,
}

impl Layout {
    /// The height of the card but the tab's content.
    fn chrome(&self) -> f32 {
        self.tabs_h + self.header_h + self.footer_h + self.help_h + self.handle_h
    }

    /// The height the content is seen through.
    #[allow(clippy::cast_precision_loss)]
    pub fn view_h(&self) -> f32 {
        self.card.h as f32 - self.chrome()
    }

    /// Where the content starts.
    pub fn top(&self) -> f32 {
        self.tabs_h + self.header_h
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.view_h()).max(0.0)
    }

    pub fn place(&self, id: ItemId) -> Place {
        self.places.get(&id).copied().unwrap_or_default()
    }
}

/// The groups of elements put together.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Line,
    Buttons,
    Pictured,
    Media,
    Info,
    Graph,
    Player,
}

fn group_of(item: &Item) -> Group {
    match &item.kind {
        Kind::Slider(_) | Kind::Cycler(_) => Group::Line,
        Kind::Button(b) if b.picture.is_some() => Group::Pictured,
        Kind::Button(_) => Group::Buttons,
        Kind::Image(_) | Kind::Qr(_) => Group::Media,
        Kind::Info(_) | Kind::Gallery { .. } => Group::Info,
        Kind::Graph(_) => Group::Graph,
        Kind::Player(_) => Group::Player,
    }
}

/// The height of a picture or a code, as a fraction of the output's.
pub fn media_height(item: &Item, output_height: f32) -> f32 {
    match &item.kind {
        Kind::Image(height) => *height,
        Kind::Qr(qr) => {
            let around = qr.card.as_ref().map_or(0.0, |card| {
                let logo = if card.logo.is_empty() { 0.0 } else { 0.25 };
                let text = if card.text.is_empty() { 0.0 } else { 1.0 / 6.0 };
                0.1 + logo + text
            });
            qr.side * (1.0 + around) / output_height
        }
        _ => 0.0,
    }
}

/// `n` cells in lines of at most `most`, the lines even.
fn columns(n: usize, most: usize) -> usize {
    let most = most.clamp(1, n.max(1));
    n.div_ceil(n.div_ceil(most).max(1)).max(1)
}

/// The measures the content is placed with.
#[derive(Clone, Copy)]
pub struct Measures {
    pub width: f32,
    pub unit: f32,
    pub row: f32,
    pub output_height: f32,
}

/// The height of a picture above a button's lines.
pub fn picture_height(width: f32) -> f32 {
    width * 9.0 / 16.0
}

/// Places the `shown` elements one under the other; their height.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
pub fn place_items(
    model: &Model,
    shown: &[ItemId],
    m: Measures,
    places: &mut HashMap<ItemId, Place>,
) -> f32 {
    let gap = 0.3 * m.unit;
    let group_gap = 0.4 * m.row;
    let item = |id: &ItemId| &model.items[id];
    let mut y = group_gap;
    let mut row = 0;
    let mut last = None;
    let mut left = shown;
    while let Some(first) = left.first() {
        let own = group_of(item(first));
        let n = left
            .iter()
            .take_while(|&id| group_of(item(id)) == own)
            .count();
        let as_row = own == Group::Buttons && n == 1;
        let group = if as_row { Group::Line } else { own };
        if last.is_some_and(|l| l != group) {
            y += group_gap;
        }
        last = Some(group);
        let (cells, after) = left.split_at(n);
        left = after;
        let grid = match group {
            Group::Buttons | Group::Pictured => {
                let most = ((m.width + gap) / (7.0 * m.unit + gap)) as usize;
                Some(columns(n, most.clamp(2, 4)))
            }
            Group::Media => Some(n),
            _ => None,
        };
        let Some(cols) = grid else {
            let height = match group {
                Group::Info => 1.05 * m.row,
                Group::Graph => 2.4 * m.row,
                Group::Player => 6.0 * m.row,
                _ => 1.25 * m.row,
            };
            for id in cells {
                let reached = !matches!(group, Group::Info | Group::Graph);
                let place = Place {
                    rect: Rect::new(0, y as i32, m.width as i32, height as i32),
                    row: reached.then_some(row),
                    as_row,
                };
                row += i32::from(reached);
                places.insert(*id, place);
                y += height;
            }
            continue;
        };
        let width = (m.width - gap * (cols - 1) as f32) / cols as f32;
        let height = match group {
            Group::Pictured => picture_height(width) + 2.0 * m.row,
            Group::Media => cells
                .iter()
                .map(|id| media_height(item(id), m.output_height) * m.output_height)
                .map(|h| h.clamp(2.0 * m.unit, 8.0 * m.unit))
                .fold(0.0, f32::max),
            _ => 2.2 * m.row,
        };
        for (k, id) in cells.iter().enumerate() {
            let (c, r) = ((k % cols) as f32, (k / cols) as f32);
            let rect = Rect::new(
                (c * (width + gap)) as i32,
                (y + r * (height + gap)) as i32,
                width as i32,
                height as i32,
            );
            let reached = group != Group::Media;
            let place = Place {
                rect,
                row: reached.then_some(row + (k / cols) as i32),
                as_row: false,
            };
            places.insert(*id, place);
        }
        let rows = n.div_ceil(cols);
        y += rows as f32 * (height + gap) - gap;
        if group != Group::Media {
            row += rows as i32;
        }
    }
    y + group_gap
}

impl GuiControlCenter {
    /// Lays the card out if something changed.
    pub(super) fn ensure_layout(&mut self) {
        if self.layout_dirty {
            self.layout_card();
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::too_many_lines
    )]
    fn layout_card(&mut self) {
        self.layout_dirty = false;
        self.dirty = true;
        let size = self.get_size();
        let area = Some(self.area).filter(|a| self.fit_content && !a.is_empty());
        let (x, top, w, h) = area.map_or((0, 0, size.x, size.y), |a| {
            (a.x, a.y, a.w as f32, a.h as f32)
        });
        let themed = self.look.size;
        let card_w = match (self.fit_content, themed.x > 0.0) {
            (false, _) => w,
            (true, true) => w * themed.x,
            (true, false) => w.min(h * 4.0 / 3.0),
        };

        let l = &mut self.layout;
        l.tabs.clear();
        l.tabs
            .extend((0..self.model.tabs.len()).filter(|&t| self.model.is_tab_visible(t)));
        // the tabs appear as their conditions are known: the first one
        // shows until one is chosen
        if (!l.tabs.contains(&self.tab) || !self.tab_chosen)
            && let Some(&first) = l.tabs.first()
            && first != self.tab
        {
            self.tab = first;
            self.scroll = 0.0;
            self.focus = Focus::None;
        }

        let empty = Vec::new();
        let items = self.model.tabs.get(self.tab).map_or(&empty, |t| &t.items);
        l.shown.clear();
        l.shown
            .extend(items.iter().filter(|&&id| self.model.is_visible(id)));
        // the sliders start after the longest name, the hidden ones'
        // included: a line that appears moves nothing
        let look = &self.look;
        l.label_w = items
            .iter()
            .map(|id| &self.model.items[id])
            .filter(|i| matches!(i.kind, Kind::Slider(_)))
            .map(|i| look.fonts.text.size_text(&i.caption, 1.0).x.ceil() + 1.0 + look.pad)
            .fold(7.0 * look.unit, f32::max);

        l.places.clear();
        let measures = Measures {
            width: card_w,
            unit: look.unit,
            row: look.row,
            output_height: self.output_height,
        };
        l.content_h = place_items(&self.model, &l.shown, measures, &mut l.places);

        let visible = |ids: &[ItemId]| ids.iter().any(|&id| self.model.is_visible(id));
        l.header_buttons.clear();
        l.header_buttons.extend(
            self.model
                .header
                .iter()
                .filter(|&&id| self.model.is_visible(id) && !self.model.items[&id].chip.is_empty()),
        );
        // from the right
        let mut right = card_w - look.pad;
        for id in l.header_buttons.iter().rev() {
            let text = look.fonts.sub.size_text(&self.model.items[id].chip, 1.0).x;
            let width = text + 2.4 * look.pad;
            let place = Place {
                rect: Rect::new((right - width) as i32, 0, width as i32, 0),
                ..Place::default()
            };
            l.places.insert(*id, place);
            right -= width + 0.4 * look.unit;
        }
        l.title_h = look.fonts.title.get_height(1.9);
        l.tabs_h = l.title_h
            + if l.tabs.len() > 1 {
                look.fonts.text.get_height(1.9)
            } else {
                0.3 * look.unit
            };
        l.header_h = if visible(&self.model.header) {
            look.fonts.footer.get_height(2.0)
        } else {
            0.0
        };
        if !l.header_buttons.is_empty() {
            let button = look.fonts.sub.get_height(1.9) + 0.5 * look.unit;
            l.header_h = l.header_h.max(button);
        }
        for id in &l.header_buttons {
            if let Some(place) = l.places.get_mut(id) {
                place.rect.y = l.tabs_h as i32;
                place.rect.h = l.header_h as i32;
            }
        }
        l.footer_h = if visible(&self.model.footer) {
            look.fonts.footer.get_height(2.2)
        } else {
            0.0
        };
        l.help_h = self.help_font.get_height(1.7);
        l.handle_h = 0.7 * look.unit;

        let max_h = h * if themed.y > 0.0 { themed.y } else { 1.0 };
        if self.fit_content {
            shorten_graphs(&self.model, l, max_h, 0.7 * look.row);
        }
        let card_h = if self.fit_content {
            max_h.min(l.chrome() + l.content_h)
        } else {
            h
        };
        let card = Rect::new(
            x + ((w - card_w) / 2.0) as i32,
            top,
            card_w as i32,
            card_h.ceil() as i32,
        );
        let moved = (card.w, card.h) != (l.card.w, l.card.h);
        l.card = card;
        self.scroll = self.scroll.clamp(0.0, l.max_scroll());

        l.reachable.clear();
        l.reachable.extend(l.shown.iter().filter(|&&id| {
            l.places.get(&id).is_some_and(|p| p.row.is_some())
                && self.model.is_enabled(&self.model.items[&id])
        }));
        let lost = match self.focus {
            Focus::None => true,
            Focus::Tabs => false,
            Focus::Header(i) => i >= l.header_buttons.len(),
            Focus::Item(id) => !l.reachable.contains(&id),
        };
        if lost {
            self.focus = l
                .reachable
                .first()
                .map_or(Focus::None, |&id| Focus::Item(id));
        }
        if moved {
            self.update_help_prompts();
        }
    }
}

/// Makes the graphs less high rather than scrolling the tab, by `most` at
/// most each.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn shorten_graphs(model: &Model, l: &mut Layout, max_h: f32, most: f32) {
    let is_graph = |id: &ItemId| matches!(model.items[id].kind, Kind::Graph(_));
    let graphs = l.shown.iter().filter(|id| is_graph(id)).count();
    let excess = l.chrome() + l.content_h - max_h;
    if graphs == 0 || excess <= 0.0 {
        return;
    }
    let shrink = (excess / graphs as f32).min(most).ceil() as i32;
    let mut shift = 0;
    for id in &l.shown {
        if let Some(place) = l.places.get_mut(id) {
            place.rect.y -= shift;
            if is_graph(id) {
                place.rect.h -= shrink;
                shift += shrink;
            }
        }
    }
    l.content_h -= shift as f32;
}
