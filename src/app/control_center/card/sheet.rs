//! The list of the choices of an element, over the card.

use super::{Focus, GuiControlCenter, Tag};
use crate::app::control_center::model::{Action, ItemId, Kind, Model};
use crate::app::control_center::shell::{has_commands, quote};
use crate::core::input_config::{Input, InputConfig, button_back, button_ok};
use crate::core::math::Vec2;
use crate::core::renderer::Rect;
use crate::core::utils::string_util;

/// The list open.
pub struct Sheet {
    pub number: u32,
    pub item: ItemId,
    /// `choice_cmd`'s names and arguments, once known.
    pub names: Option<String>,
    pub arguments: Option<String>,
    /// The names of the choices, once known.
    pub choices: Vec<Option<String>>,
    /// The names and what they do, once everything is known.
    pub options: Option<Vec<(String, Action)>>,
    /// The choice in use.
    pub current: Option<usize>,
    pub cursor: usize,
    pub scroll: f32,
}

impl Sheet {
    /// Makes the options when their names and arguments are all there.
    fn complete(&mut self, model: &Model) {
        let Some(item) = model.items.get(&self.item) else {
            return;
        };
        let Kind::Cycler(cycler) = &item.kind else {
            return;
        };
        let (Some(names), Some(arguments), true) = (
            &self.names,
            &self.arguments,
            self.choices.iter().all(Option::is_some),
        ) else {
            return;
        };
        let mut arguments = arguments.split('\n');
        let mut options = Vec::new();
        for name in names.split('\n') {
            let argument = arguments.next().filter(|_| !cycler.arguments.is_empty());
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let mut action = cycler.action.clone();
            if let Some(argument) = argument {
                action.command += " ";
                action.command += &quote(argument.trim());
            }
            options.push((name.to_owned(), action));
        }
        for (name, (_, action)) in self.choices.iter().flatten().zip(&cycler.choices) {
            if !name.trim().is_empty() {
                options.push((name.clone(), action.clone()));
            }
        }
        self.current = current(&options, model.text(item));
        self.cursor = self.current.unwrap_or(0);
        self.options = Some(options);
    }

    pub fn len(&self) -> usize {
        self.options.as_ref().map_or(0, Vec::len)
    }
}

/// The option that `value` is.
fn current(options: &[(String, Action)], value: &str) -> Option<usize> {
    let value = string_util::to_lower(value.trim());
    if value.is_empty() {
        return None;
    }
    options
        .iter()
        .rposition(|(name, _)| string_util::to_lower(name) == value)
}

impl GuiControlCenter {
    pub(super) fn open_sheet(&mut self, id: ItemId) {
        let Some(item) = self.model.items.get_mut(&id) else {
            return;
        };
        let Kind::Cycler(cycler) = &mut item.kind else {
            return;
        };
        cycler.pending = None;
        self.sheets_opened = self.sheets_opened.wrapping_add(1);
        let number = self.sheets_opened;
        // what is written in the file is known at once
        let known = |text: &str| (!has_commands(text)).then(|| text.to_owned());
        let mut sheet = Sheet {
            number,
            item: id,
            names: known(&cycler.names),
            arguments: known(&cycler.arguments),
            choices: cycler.choices.iter().map(|(n, _)| known(n)).collect(),
            options: None,
            current: None,
            cursor: 0,
            scroll: 0.0,
        };
        if sheet.names.is_none() {
            let tag = Tag::SheetNames(number);
            self.shell.expand(&cycler.names, cycler.ttl, tag);
        }
        if sheet.arguments.is_none() {
            let tag = Tag::SheetArguments(number);
            self.shell.expand(&cycler.arguments, cycler.ttl, tag);
        }
        for (i, (name, _)) in cycler.choices.iter().enumerate() {
            if sheet.choices[i].is_none() {
                let tag = Tag::SheetChoice(number, i);
                self.shell.expand(name, cycler.ttl, tag);
            }
        }
        sheet.complete(&self.model);
        self.focus = Focus::Item(id);
        self.repeat = None;
        self.sheet = Some(sheet);
        self.dirty = true;
        self.show_cursor();
    }

    /// Fills the list opened with `number`, if it is still open.
    pub(super) fn with_sheet(&mut self, number: u32, fill: impl FnOnce(&mut Sheet)) {
        if let Some(sheet) = self.sheet.as_mut().filter(|s| s.number == number) {
            fill(sheet);
            sheet.complete(&self.model);
            self.dirty = true;
            self.show_cursor();
        }
    }

    fn apply_sheet(&mut self, index: usize) {
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        let id = sheet.item;
        let options = sheet.options.take().unwrap_or_default();
        let Some((name, action)) = options.into_iter().nth(index) else {
            return;
        };
        self.sheet = None;
        self.show_pending(id, &name);
        self.run_action(id, action);
    }

    pub(super) fn sheet_input(&mut self, config: &InputConfig, input: Input) {
        let Some(sheet) = self.sheet.as_mut().filter(|_| input.value != 0) else {
            return;
        };
        let n = sheet.len();
        if config.is_mapped_to(button_back(), input) {
            self.sheet = None;
        } else if n == 0 {
            // (still loading)
        } else if config.is_mapped_to(button_ok(), input) {
            let cursor = sheet.cursor;
            self.apply_sheet(cursor);
        } else if config.is_mapped_like("up", input) {
            sheet.cursor = (sheet.cursor + n - 1) % n;
            self.show_cursor();
        } else if config.is_mapped_like("down", input) {
            sheet.cursor = (sheet.cursor + 1) % n;
            self.show_cursor();
        }
    }

    /// Scrolls the list to its cursor.
    #[allow(clippy::cast_precision_loss)]
    fn show_cursor(&mut self) {
        let row = self.look.row;
        let visible = self.sheet_rect().1 as f32;
        if let Some(sheet) = &mut self.sheet {
            let top = sheet.cursor as f32 * row;
            sheet.scroll = sheet.scroll.min(top).max(top + row - visible * row);
        }
    }

    pub(super) fn sheet_title_h(&self) -> f32 {
        self.look.fonts.title.get_height(1.8)
    }

    /// The list's place on the card, and how many lines of it show.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(super) fn sheet_rect(&self) -> (Rect, usize) {
        let n = self.sheet.as_ref().map_or(0, Sheet::len).max(1);
        let (row, unit) = (self.look.row, self.look.unit);
        let title = self.sheet_title_h();
        let (card_w, card_h) = (self.layout.card.w as f32, self.layout.card.h as f32);
        let w = (card_w * 0.92).min((card_w * 0.6).max(20.0 * unit));
        let most = ((card_h * 0.9 - title) / row).floor().max(2.0) as usize;
        let visible = n.min(most);
        let h = title + visible as f32 * row + 0.3 * unit;
        let rect = Rect::new(
            ((card_w - w) / 2.0) as i32,
            ((card_h - h) / 2.0).max(0.0) as i32,
            w as i32,
            h as i32,
        );
        (rect, visible)
    }

    /// The scroll kept inside the list (a finger or the wheel moves it).
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn sheet_scroll(&self, visible: usize) -> f32 {
        self.sheet.as_ref().map_or(0.0, |sheet| {
            let hidden = sheet.len().saturating_sub(visible);
            sheet.scroll.clamp(0.0, hidden as f32 * self.look.row)
        })
    }

    /// A touch while the list is open: outside of it, it closes.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(super) fn click_sheet(&mut self, p: Vec2) {
        let (rect, visible) = self.sheet_rect();
        if !super::contains(rect, p) {
            self.sheet = None;
            return;
        }
        let y = p.y - rect.y as f32 - self.sheet_title_h();
        if y >= 0.0 && y < visible as f32 * self.look.row {
            self.apply_sheet_at((y + self.sheet_scroll(visible)) / self.look.row);
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn apply_sheet_at(&mut self, line: f32) {
        let line = line as usize;
        if self.sheet.as_ref().is_some_and(|s| line < s.len()) {
            self.apply_sheet(line);
        }
    }
}
