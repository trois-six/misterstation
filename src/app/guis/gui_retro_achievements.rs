//! The RetroAchievements profile (Batocera's `GuiRetroAchievements`,
//! re-implemented from its behavior; not part of RetroPie ES): the user's
//! avatar, points and rank, then the recently played games with their
//! progress. A opens a game's achievements, X launches the matching local
//! game.
//!
//! Also the parts the achievements screens share: the progress bar
//! ([`RetroAchievementProgress`]), the rows ([`AchievementRow`]) and the
//! launch of a local game ([`launch`]).
//!
//! Cost: nothing until opened; then one request on the background worker
//! (the profile is reused for [`cache::LIFETIME`]), and the badges, each
//! downloaded to memory the first time it is drawn.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_game_achievements;
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::retro_achievements::{
    self as ra, Account, RetroAchievementGame, RetroAchievementInfo, cache,
};
use crate::core::components::component_list::{ComponentListRow, UpdateType};
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::text_component::TextComponent;
use crate::core::components::web_image_component::WebImageComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::Transform;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::window;

/// Batocera's `RETROACHIEVEMENTS_SOFTCORE_COLOR`.
pub const SOFTCORE_COLOR: u32 = 0x0B71_C1FF;
/// Batocera's `RETROACHIEVEMENTS_HARDCORE_COLOR`.
pub const HARDCORE_COLOR: u32 = 0xCC99_00FF;

/// `IMAGESIZE`: the badge size (48 px at 720p).
fn image_size() -> f32 {
    renderer::get_screen_height() as f32 * (48.0 / 720.0)
}

/// `IMAGESPACER`.
fn image_spacer() -> f32 {
    renderer::get_screen_height() as f32 * (10.0 / 720.0)
}

/// `PROGRESSHEIGHT`.
fn progress_height() -> f32 {
    renderer::get_screen_height() as f32 * 0.008
}

// Launch ----------------------------------------------------------------------

/// What the screens call on the view controller (swapped in the tests).
mod ext {
    #[cfg(not(test))]
    pub fn launch(game: &crate::app::file_data::FileDataRef) {
        use crate::core::math::Vec3;
        use crate::core::renderer;
        let center = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        crate::app::views::view_controller::get().launch(game, center);
    }

    #[cfg(test)]
    thread_local! {
        pub static LAUNCHED: std::cell::RefCell<Vec<String>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    #[cfg(test)]
    pub fn launch(game: &crate::app::file_data::FileDataRef) {
        LAUNCHED.with(|l| l.borrow_mut().push(game.get_name()));
    }
}

/// Closes every menu and launches `game` (Batocera deletes the GUIs above
/// the view controller, then `ViewController::launch`). The session's
/// results are forgotten: playing changes them.
pub fn launch(game: &FileDataRef) {
    let game = game.clone();
    window::defer(move || {
        gui_settings::delete_guis_above_view_controller();
        cache::clear();
        ext::launch(&game);
    });
}

/// The games launched (tests).
#[cfg(test)]
pub fn take_launched() -> Vec<String> {
    ext::LAUNCHED.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

// Progress bar ----------------------------------------------------------------

/// `RetroAchievementProgress`: a bar of the achievements won (softcore in
/// blue, hardcore in gold over it) with a label.
pub struct RetroAchievementProgress {
    base: GuiComponentBase,
    softcore: i32,
    hardcore: i32,
    max: i32,
    text: Rc<RefCell<TextComponent>>,
}

impl RetroAchievementProgress {
    pub fn new(softcore: i32, hardcore: i32, max: i32, label: &str) -> Self {
        let theme = menu_theme();
        let mut text = TextComponent::with_text(
            label,
            theme.text_small_font(),
            theme.text_color,
            Alignment::Center,
        );
        text.set_vertical_alignment(Alignment::Center);
        Self {
            base: GuiComponentBase::new(),
            softcore,
            hardcore,
            max,
            text: gui_component::make(text),
        }
    }

    /// The label.
    pub fn label(&self) -> String {
        self.text.borrow().text().to_owned()
    }
}

impl GuiComponent for RetroAchievementProgress {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let padding = size.x * 0.1;
        let y = (size.y + progress_height()) / 2.0;
        let mut text = self.text.borrow_mut();
        let height = text.get_font().map_or(0.0, |f| f.get_letter_height());
        text.set_position(padding, y, 0.0);
        text.set_size(size.x - 2.0 * padding, height);
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.text.borrow_mut().set_opacity(opacity);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        let size = self.base.size();
        let padding = (size.x * 0.1).trunc();
        let w = (size.x - 2.0 * padding).trunc();
        let height = progress_height();
        let y = size.y / 2.0 - 1.5 * height;

        renderer::set_matrix(&trans);
        renderer::draw_rect(padding, y, w, height, 0xFFFF_FF28, 0xFFFF_FF28);
        if self.max > 0 {
            if self.softcore > 0 && self.softcore > self.hardcore {
                let cur = (w * self.softcore as f32 / self.max as f32).trunc();
                renderer::draw_rect(padding, y, cur, height, SOFTCORE_COLOR, SOFTCORE_COLOR);
            }
            if self.hardcore > 0 {
                let cur = (w * self.hardcore as f32 / self.max as f32).trunc();
                renderer::draw_rect(padding, y, cur, height, HARDCORE_COLOR, HARDCORE_COLOR);
            }
        }
        self.text.borrow_mut().render(&trans);
    }
}

// Rows ------------------------------------------------------------------------

/// A row of the achievements screens: a badge, a title line, a smaller
/// description line and an optional progress bar at the right (Batocera's
/// `RetroAchievementEntry` and `GameAchievementEntry`).
pub struct AchievementRow {
    base: GuiComponentBase,
    image: Rc<RefCell<WebImageComponent>>,
    title: Rc<RefCell<TextComponent>>,
    description: Rc<RefCell<TextComponent>>,
    progress: Option<Rc<RefCell<RetroAchievementProgress>>>,
}

impl AchievementRow {
    /// A row of `badge` (a URL or a resource), `title`, `description` and
    /// `progress`.
    pub fn new(
        badge: &str,
        title: &str,
        description: &str,
        progress: Option<RetroAchievementProgress>,
    ) -> Self {
        let theme = menu_theme();
        let mut base = GuiComponentBase::new();

        let image = gui_component::make(WebImageComponent::new());
        let mut title = TextComponent::with_text(
            title,
            theme.text_font(),
            theme.text_color,
            Alignment::start(),
        );
        title.set_vertical_alignment(Alignment::Center);
        let mut desc = TextComponent::with_text(
            description,
            theme.text_small_font(),
            theme.text_color,
            Alignment::start(),
        );
        desc.set_vertical_alignment(Alignment::Center);
        desc.set_opacity(192);
        let title = gui_component::make(title);
        let description = gui_component::make(desc);
        let progress = progress.map(gui_component::make);

        base.add_child(image.clone());
        base.add_child(title.clone());
        base.add_child(description.clone());
        if let Some(p) = &progress {
            base.add_child(p.clone());
        }

        let text_height = theme.text_font().get_height(DEFAULT_LINE_SPACING);
        let small_height = theme.text_small_font().get_height(DEFAULT_LINE_SPACING);
        let height = (image_size() + image_spacer()).max(text_height + small_height);
        {
            let mut img = image.borrow_mut();
            img.image_mut()
                .set_max_size(height - image_spacer(), height - image_spacer());
            img.set_image(
                if badge.is_empty() {
                    ":/cartridge.svg"
                } else {
                    badge
                },
                false,
            );
        }

        let mut row = Self {
            base,
            image,
            title,
            description,
            progress,
        };
        row.set_size(0.0, height);
        row
    }

    /// The badge (to dim it).
    pub fn image(&self) -> &Rc<RefCell<WebImageComponent>> {
        &self.image
    }

    /// The title line.
    pub fn title(&self) -> String {
        self.title.borrow().text().to_owned()
    }

    /// The description line.
    pub fn description(&self) -> String {
        self.description.borrow().text().to_owned()
    }

    /// The progress bar's label.
    pub fn progress_label(&self) -> Option<String> {
        self.progress.as_ref().map(|p| p.borrow().label())
    }

    /// Dims the row (a game that is not on this system: Batocera's 120
    /// opacity and grey badge).
    pub fn dim(&mut self) {
        let mut img = self.image.borrow_mut();
        img.image_mut().set_color_shift(0x8080_8080);
        img.set_opacity(120);
        drop(img);
        self.description.borrow_mut().set_opacity(120);
        self.title.borrow_mut().set_opacity(153);
        if let Some(p) = &self.progress {
            p.borrow_mut().set_opacity(120);
        }
    }
}

impl GuiComponent for AchievementRow {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let spacer = image_spacer();
        let badge = size.y - spacer;
        let theme = menu_theme();
        let text_height = theme.text_font().get_height(DEFAULT_LINE_SPACING);
        let small_height = theme.text_small_font().get_height(DEFAULT_LINE_SPACING);
        let top = ((size.y - text_height - small_height) / 2.0).max(0.0);

        {
            let mut img = self.image.borrow_mut();
            let img_size = img.get_size();
            img.set_position((badge - img_size.x) / 2.0, (size.y - img_size.y) / 2.0, 0.0);
        }

        let x = badge + spacer;
        let progress_width = if self.progress.is_some() {
            size.x * 0.25
        } else {
            0.0
        };
        let text_width = (size.x - x - progress_width).max(0.0);
        {
            let mut t = self.title.borrow_mut();
            t.set_position(x, top, 0.0);
            t.set_size(text_width, text_height);
        }
        {
            let mut d = self.description.borrow_mut();
            d.set_position(x, top + text_height, 0.0);
            d.set_size(text_width, small_height);
        }
        if let Some(p) = &self.progress {
            let mut p = p.borrow_mut();
            p.set_position(size.x - progress_width, 0.0, 0.0);
            p.set_size(progress_width, size.y);
        }
    }
}

/// Puts a row in a settings menu, with `user_data` (the local game's
/// RetroAchievements id) and `on_accept`.
fn add_row(
    s: &mut GuiSettings,
    row: AchievementRow,
    user_data: &str,
    on_accept: Option<Rc<dyn Fn()>>,
) -> Rc<RefCell<AchievementRow>> {
    let row = gui_component::make(row);
    let mut list_row = ComponentListRow::new();
    if let Some(f) = on_accept {
        list_row.make_accept_input_handler(move || f());
    }
    list_row.add_element(row.clone() as ComponentRef, true, true);
    s.menu()
        .borrow_mut()
        .add_row_ex(&list_row, false, false, user_data);
    row
}

/// Batocera's `centerWindow`: the menu as tall as 90 % of the screen,
/// centered.
pub fn center_window(s: &mut GuiSettings) {
    let menu = s.menu().clone();
    let mut menu = menu.borrow_mut();
    menu.set_max_height(renderer::get_screen_height() as f32 * 0.901);
    menu.update_size();
    let size = menu.get_size();
    menu.set_position(
        (renderer::get_screen_width() as f32 - size.x) / 2.0,
        (renderer::get_screen_height() as f32 - size.y) / 2.0,
        0.0,
    );
}

/// The image drawn at the left of a menu's title (Batocera's
/// `setTitleImage`).
pub struct TitleImage(Rc<RefCell<WebImageComponent>>);

impl TitleImage {
    pub fn new(url: &str) -> Self {
        let image = gui_component::make(WebImageComponent::new());
        image.borrow_mut().set_image(url, false);
        Self(image)
    }

    pub fn update(&self, delta_time: i32) {
        self.0.borrow_mut().update(delta_time);
    }

    /// Draws the image in the title row of `s`'s menu.
    pub fn render(&self, s: &mut GuiSettings, parent_trans: &Transform) {
        let menu = s.menu().clone();
        let mut menu = menu.borrow_mut();
        let height = menu.get_title_height() * 0.8;
        let pad = menu.get_title_height() * 0.1;
        let trans = *parent_trans * s.get_transform() * menu.get_transform();
        let mut image = self.0.borrow_mut();
        image.image_mut().set_max_size(height, height);
        image.set_position(pad * 2.0, pad, 0.0);
        image.render(&trans);
    }
}

// The profile -----------------------------------------------------------------

/// `GuiRetroAchievements::show`: the profile, from the session's cache or
/// a request made under the busy popup; an error shows a message.
pub fn show() {
    if let Some(info) = cache::profile() {
        push(info);
        return;
    }
    let account = Account::current();
    let renewal = ra::token_renewal();
    let transport = ra::transport();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| {
            let summary = ra::get_user_summary(transport.as_ref(), &account, 100);
            let token =
                renewal.map(|(user, password)| ra::login(transport.as_ref(), &user, &password));
            (ra::to_retro_achievement_info(&summary), token)
        },
        Some(Box::new(
            |(info, token): (RetroAchievementInfo, Option<Result<String, String>>)| {
                if let Some(token) = token {
                    ra::apply_token(token);
                }
                if info.username.is_empty() {
                    let text = if info.error.is_empty() {
                        tr("AN ERROR OCCURRED").to_owned()
                    } else {
                        format!("{}\r\n{}", tr("AN ERROR OCCURRED"), info.error)
                    };
                    window::push_gui(gui_component::make(GuiMsgBox::new(&text)));
                } else {
                    cache::set_profile(&info);
                    push(info);
                }
            },
        )),
    )));
}

fn push(info: RetroAchievementInfo) {
    window::push_gui(gui_component::make(GuiRetroAchievements::new(&info)));
}

#[cfg(test)]
thread_local! {
    /// The network state the tests give [`open_from_system_view`].
    pub static TEST_CONNECTED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether a network is up (Batocera's `getIpAddress() != "NOT
/// CONNECTED"`): a default route, cached a few seconds by the status
/// overlay's check.
#[cfg(not(test))]
fn network_connected() -> bool {
    crate::core::components::system_status::network_connected()
}

#[cfg(test)]
fn network_connected() -> bool {
    TEST_CONNECTED.get()
}

/// The `cheevos` action of the system view (Batocera's
/// `SystemView::onAction`, from a theme element or a click): the profile
/// when RetroAchievements is on with a user name and its entry is not in
/// the main menu (`RetroachievementsMenuitem` off); without a network, a
/// message instead; otherwise nothing.
pub fn open_from_system_view() {
    if ra::is_active() && !crate::core::settings::get_bool("RetroachievementsMenuitem") {
        if network_connected() {
            show();
        } else {
            window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "YOU ARE NOT CONNECTED TO A NETWORK",
            ))));
        }
    }
}

/// The description line of a played game (`"%d of %d softcore points"`,
/// `"%d of %d hardcore points"`).
pub fn game_points(game: &RetroAchievementGame) -> String {
    let mut desc = String::new();
    if game.score_hardcore != game.score_softcore || game.score_hardcore == 0 {
        desc = format!(
            "{} of {} softcore points",
            game.score_softcore, game.possible_score
        );
    }
    if game.score_hardcore != 0 {
        if !desc.is_empty() {
            desc.push_str(" - ");
        }
        desc.push_str(&format!(
            "{} of {} hardcore points",
            game.score_hardcore, game.possible_score
        ));
    }
    desc
}

/// The progress label of a played game (`"%d%% (%d of %d)"`).
pub fn game_progress(game: &RetroAchievementGame) -> String {
    let percent = if game.total_achievements == 0 {
        0
    } else {
        (game.won_achievements_softcore as f32 * 100.0 / game.total_achievements as f32).round()
            as i32
    };
    format!(
        "{percent}% ({} of {})",
        game.won_achievements_softcore, game.total_achievements
    )
}

/// `GuiRetroAchievements`.
pub struct GuiRetroAchievements {
    settings: GuiSettings,
    title_image: Option<TitleImage>,
    /// The local games, by RetroAchievements id.
    games: HashMap<String, FileDataRef>,
}

impl GuiRetroAchievements {
    pub fn new(ra: &RetroAchievementInfo) -> Self {
        let mut s = GuiSettings::new(&format!("{} - {}", tr("RETROACHIEVEMENTS"), ra.username));
        // Required for WebImageComponent
        s.set_update_type(UpdateType::Always);

        if !ra.error.is_empty() {
            s.set_subtitle(&ra.error);
            return Self {
                settings: s,
                title_image: None,
                games: HashMap::new(),
            };
        }

        let mut txt = format!(
            "Softcore points: {}\nPoints (hardcore): {}",
            ra.soft_points, ra.points
        );
        if !ra.rank.is_empty() {
            txt.push_str(&format!("\nRank: {}", ra.rank));
        }
        s.set_subtitle(&txt);

        let title_image = (!ra.userpic.is_empty()).then(|| TitleImage::new(&ra.userpic));

        let games = ra::local_games();
        for game in &ra.games {
            let file = games.get(&game.id).cloned();
            let (name, console) = match &file {
                Some(f) => (
                    f.get_name(),
                    f.get_source_file_data()
                        .get_system()
                        .get_full_name()
                        .to_owned(),
                ),
                None => (game.name.clone(), game.console_name.clone()),
            };
            let progress = RetroAchievementProgress::new(
                game.won_achievements_softcore,
                game.won_achievements_hardcore,
                game.total_achievements,
                &game_progress(game),
            );
            let row = AchievementRow::new(
                &game.badge,
                &format!("{name}  [{console}]"),
                &game_points(game),
                Some(progress),
            );
            let on_accept: Option<Rc<dyn Fn()>> = if game.id.is_empty() {
                None
            } else {
                let id = crate::core::utils::string_util::to_integer(&game.id);
                Some(Rc::new(move || gui_game_achievements::show(id)))
            };
            let user_data = file
                .as_ref()
                .map(|f| f.metadata.borrow().get("cheevosId").to_owned())
                .unwrap_or_default();
            let row = add_row(&mut s, row, &user_data, on_accept);
            if file.is_none() {
                row.borrow_mut().dim();
            }
        }

        s.menu()
            .borrow()
            .list()
            .borrow_mut()
            .set_cursor_changed_callback(Some(Rc::new(|_| {
                window::request_help_prompts_update();
            })));

        center_window(&mut s);
        Self {
            settings: s,
            title_image,
            games,
        }
    }

    /// The menu (tests).
    pub fn settings(&self) -> &GuiSettings {
        &self.settings
    }

    /// The local game of the selected row.
    fn selected_game(&self) -> Option<FileDataRef> {
        let menu = self.settings.menu().borrow();
        if menu.size() == 0 {
            return None;
        }
        self.games.get(&menu.get_selected()).cloned()
    }
}

impl GuiComponent for GuiRetroAchievements {
    fn base(&self) -> &GuiComponentBase {
        self.settings.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.settings.base_mut()
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to("x", input) && input.value != 0 {
            if let Some(game) = self.selected_game() {
                launch(&game);
            }
            return true;
        }
        self.settings.input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.settings.update(delta_time);
        if let Some(image) = &self.title_image {
            image.update(delta_time);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.settings.render(parent_trans);
        if let Some(image) = &self.title_image {
            image.render(&mut self.settings, parent_trans);
        }
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = vec![
            ("b".to_owned(), "back".to_owned()),
            ("a".to_owned(), "view details".to_owned()),
        ];
        if self.selected_game().is_some() {
            prompts.push(("x".to_owned(), "launch".to_owned()));
        }
        prompts
    }
}

#[cfg(test)]
mod tests;
