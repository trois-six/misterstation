//! A game's achievements (Batocera's `GuiGameAchievements`, re-implemented
//! from its behavior; not part of RetroPie ES): the game's icon and title,
//! the user's progress (achievements won in softcore and hardcore, points),
//! then each achievement with its badge (dimmed while locked), its
//! description, points and unlock date. LAUNCH (and X) starts the local
//! game with that RetroAchievements id.
//!
//! Opened from the profile, from the game lists' `cheevos` media action
//! ([`show_for_game`]) and from the game menu.
//!
//! Cost: nothing until opened; then one request on the background worker
//! (reused for [`cache::LIFETIME`]) and the badges as they are drawn.

use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_retro_achievements::{AchievementRow, TitleImage, center_window, launch};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::retro_achievements::{
    self as ra, Account, Achievement, GameInfoAndUserProgress, cache,
};
use crate::core::components::component_list::{ComponentListRow, UpdateType};
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::Transform;
use crate::core::utils::string_util;
use crate::core::window;

/// `GuiGameAchievements::show(window, gameId)`: from the session's cache,
/// or a request made under the busy popup; an error shows a message.
pub fn show(game_id: i32) {
    if let Some(info) = cache::game(game_id) {
        push(info);
        return;
    }
    let account = Account::current();
    let transport = ra::transport();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| ra::get_game_info_and_user_progress(transport.as_ref(), &account, game_id),
        Some(Box::new(|info: GameInfoAndUserProgress| {
            if info.id == 0 {
                let text = if info.title.is_empty() {
                    tr("AN ERROR OCCURRED").to_owned()
                } else {
                    format!("{}\r\n{}", tr("AN ERROR OCCURRED"), info.title)
                };
                window::push_gui(gui_component::make(GuiMsgBox::new(&text)));
            } else {
                cache::set_game(&info);
                push(info);
            }
        })),
    )));
}

fn push(info: GameInfoAndUserProgress) {
    window::push_gui(gui_component::make(GuiGameAchievements::new(&info)));
}

/// The game lists' `cheevos` action (Batocera's `ISimpleGameListView`): the
/// achievements of the game's `cheevosId`, nothing without one.
pub fn show_for_game(game: &FileDataRef) {
    let id = string_util::to_integer(
        game.get_source_file_data()
            .metadata
            .borrow()
            .get("cheevosId"),
    );
    if id != 0 {
        show(id);
    }
}

/// The description line of an achievement: its description, points and
/// unlock date (`\u{F091}` is the trophy icon of Batocera's font).
pub fn achievement_description(a: &Achievement) -> String {
    let mut desc = format!("{} - Points: {}", a.description, a.points);
    if !a.date_earned_hardcore.is_empty() {
        desc.push_str("  \u{F091}  ");
        desc.push_str(&locale::fmt(
            tr("Unlocked on: {} - HARDCORE MODE"),
            &[&a.date_earned_hardcore],
        ));
    } else if !a.date_earned.is_empty() {
        desc.push_str(&format!("  \u{F091}  Unlocked on: {}", a.date_earned));
    }
    desc
}

/// The stats of the header: achievements won (softcore, hardcore), points
/// and completion (Batocera draws the labels, values and a progress bar
/// under the title; here they are the subtitle's lines).
pub fn summary(info: &GameInfoAndUserProgress) -> String {
    if info.achievements.is_empty() {
        return tr("THIS GAME HAS NO ACHIEVEMENTS YET").to_owned();
    }
    let (user_points, total_points) = info.points();
    let percent =
        (info.num_awarded_to_user as f32 * 100.0 / info.achievements.len() as f32).round() as i32;
    format!(
        "Achievements (softcore): {}/{}\nAchievements (hardcore): {}/{}\nPoints: {user_points}/{total_points} - {percent}% complete",
        info.num_awarded_to_user,
        info.num_achievements,
        info.num_awarded_to_user_hardcore,
        info.num_achievements,
    )
}

/// `GuiGameAchievements`.
pub struct GuiGameAchievements {
    settings: GuiSettings,
    title_image: TitleImage,
    /// The local game (`mFile`).
    file: Option<FileDataRef>,
}

impl GuiGameAchievements {
    pub fn new(info: &GameInfoAndUserProgress) -> Self {
        let file = ra::find_game(&info.id.to_string());
        let mut s = match &file {
            Some(f) => {
                let f = f.clone();
                GuiSettings::new_with_button(
                    &info.title,
                    tr("LAUNCH"),
                    Some(Rc::new(move || launch(&f))),
                )
            }
            None => GuiSettings::new(&info.title),
        };
        // Required for WebImageComponent
        s.set_update_type(UpdateType::Always);
        s.set_subtitle(&summary(info));

        for a in &info.achievements {
            let row =
                AchievementRow::new(&a.badge_url(), &a.title, &achievement_description(a), None);
            if !a.is_earned() {
                row.image().borrow_mut().set_opacity(120);
            }
            let row = gui_component::make(row);
            let mut list_row = ComponentListRow::new();
            list_row.add_element(row as ComponentRef, true, true);
            s.menu()
                .borrow_mut()
                .add_row_ex(&list_row, false, false, &a.id);
        }

        center_window(&mut s);
        Self {
            settings: s,
            title_image: TitleImage::new(&info.image_url()),
            file,
        }
    }

    /// The menu (tests).
    pub fn settings(&self) -> &GuiSettings {
        &self.settings
    }
}

impl GuiComponent for GuiGameAchievements {
    fn base(&self) -> &GuiComponentBase {
        self.settings.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.settings.base_mut()
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to("x", input) && input.value != 0 {
            if let Some(file) = &self.file {
                launch(file);
            }
            return true;
        }
        self.settings.input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.settings.update(delta_time);
        self.title_image.update(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.settings.render(parent_trans);
        self.title_image.render(&mut self.settings, parent_trans);
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = vec![("b".to_owned(), "back".to_owned())];
        if self.file.is_some() {
            prompts.push(("x".to_owned(), "launch".to_owned()));
        }
        prompts
    }
}
