//! The menus of the network music sources ([`crate::core::streaming`]),
//! after Batocera's `openMusicServiceSettings` and
//! `GuiMusicServicePairing`, and the MUSIC PLAYER window (not in
//! Batocera, whose player is its control center and web page):
//!
//! * [`add_source_rows`]: MUSIC SOURCE, a page per service and the MUSIC
//!   PLAYER, in SOUND SETTINGS;
//! * [`open_service_page`]: the account (LINK / UNLINK) and the PLAYLIST;
//! * [`open_pairing`]: the code to enter on another device, or the
//!   server's address, user name and password;
//! * [`open_music_player`]: now playing, pause, previous, next, source and
//!   volume.
//!
//! The windows showing something that changes by itself are
//! [`LiveSettings`]: their rows are built again when it does.
//!
//! The network is only used by a background call the user started
//! (choosing a playlist, linking an account), which leaving cancels.

use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use super::gui_loading::GuiLoading;
use super::gui_settings::{self, GuiSettings, SliderStore};
use crate::core::audio_manager;
use crate::core::components::menu_theme::menu_text;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::installation;
use crate::core::locale::{self, tr};
use crate::core::resources::font::Alignment;
use crate::core::streaming::account::{Account, Details, Step};
use crate::core::streaming::net::{Client, Result, StreamError};
use crate::core::streaming::provider::Playlist;
use crate::core::streaming::{self, Service};
use crate::core::window;

/// A `GuiSettings` whose rows are built again when what they show changes.
struct LiveSettings {
    settings: GuiSettings,
    /// What the rows show, in short; `None` closes the window.
    watch: Box<dyn Fn() -> Option<u64>>,
    build: Box<dyn Fn(&mut GuiSettings)>,
    shown: u64,
}

impl LiveSettings {
    fn new(
        title: &str,
        watch: impl Fn() -> Option<u64> + 'static,
        build: impl Fn(&mut GuiSettings) + 'static,
    ) -> Self {
        let mut this = Self {
            settings: GuiSettings::new(title),
            shown: watch().unwrap_or(0),
            watch: Box::new(watch),
            build: Box::new(build),
        };
        (this.build)(&mut this.settings);
        this.settings.update_size();
        this
    }

    /// Builds the rows again if needed, keeping the cursor on its row.
    fn refresh(&mut self) {
        let Some(now) = (self.watch)() else {
            self.settings.close();
            return;
        };
        if now == self.shown {
            return;
        }
        self.shown = now;
        let menu = self.settings.menu().clone();
        let (cursor, on_buttons) = {
            let m = menu.borrow();
            (m.get_cursor_index(), m.is_cursor_to_buttons())
        };
        self.settings.clear();
        self.settings.clear_save_funcs();
        (self.build)(&mut self.settings);
        self.settings.update_size();
        let size = menu.borrow().size();
        if size > 0 {
            let list = menu.borrow().list().clone();
            list.borrow_mut()
                .set_cursor_to_row(cursor.clamp(0, size - 1), true);
        }
        if on_buttons {
            menu.borrow_mut().set_cursor_to_buttons();
        }
        window::request_help_prompts_update();
    }
}

impl GuiComponent for LiveSettings {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.settings)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.settings)
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let consumed = self.settings.input(config, input);
        self.refresh();
        consumed
    }
    fn update(&mut self, delta_time: i32) {
        self.settings.update(delta_time);
        self.refresh();
    }
    fn top_window(&mut self, is_top: bool) {
        self.settings.top_window(is_top);
        if is_top {
            self.refresh();
        }
    }
    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.settings.get_help_prompts()
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// A row that only informs.
fn info(s: &mut GuiSettings, label: &str, value: &str) {
    s.add_with_label(label, menu_text(value, Alignment::Right));
}

/// An entry with the value it changes.
fn valued(s: &mut GuiSettings, label: &str, value: &str, func: impl Fn() + 'static) {
    s.add_with_label_ex(
        label,
        Some(menu_text(value, Alignment::Right)),
        false,
        Some(Rc::new(func)),
    );
}

fn message(text: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new(text)));
}

/// What to tell the user of `error`.
fn error_text(error: &StreamError) -> &'static str {
    match error {
        StreamError::Clock => tr("THE DATE AND TIME MUST BE SET FIRST"),
        StreamError::Certificate => tr("THE SERVER'S CERTIFICATE IS NOT TRUSTED"),
        StreamError::Unauthorized => tr("THE ACCOUNT WAS REFUSED, OR THE CODE EXPIRED"),
        StreamError::NotLinked => tr("LINK THE ACCOUNT FIRST"),
        StreamError::NothingToPlay => tr("NOTHING TO PLAY"),
        StreamError::Offline(_) => tr("THE SERVICE DID NOT ANSWER"),
        _ => tr("UNEXPECTED ANSWER FROM THE SERVICE"),
    }
}

/// The rows of the MUSIC group, after FRONTEND MUSIC; none in a build
/// without the music decoders.
pub fn add_source_rows(s: &mut GuiSettings) {
    let services = streaming::services();
    if services.is_empty() {
        return;
    }
    add_source_list(s);
    for service in &services {
        let service = *service;
        s.add_sub_menu(&service.name().to_uppercase(), move || {
            open_service_page(service);
        });
    }
    s.add_sub_menu(tr("MUSIC PLAYER"), open_music_player);

    // the games' own sound is Batocera's mixer's: only its daemons play on
    if installation::is_batocera() && services.iter().any(|s| s.uses_daemon()) {
        s.add_switch(
            tr("STREAM IN GAMES"),
            "",
            streaming::STREAM_IN_GAMES,
            true,
            None,
        );
        s.add_slider(
            tr("MUSIC VOLUME IN GAMES"),
            "",
            streaming::INGAME_VOLUME,
            SliderStore::Int,
            0.0,
            100.0,
            5.0,
            "%",
            None,
        );
    }
}

/// MUSIC SOURCE, applied at once.
fn add_source_list(s: &mut GuiSettings) {
    let list = OptionListComponent::<String>::new(tr("MUSIC SOURCE"), false);
    let selected = streaming::selected();
    {
        let mut l = list.borrow_mut();
        l.add(tr("LOCAL FILES"), String::new(), selected.is_none());
        for service in streaming::services() {
            l.add(
                &service.name().to_uppercase(),
                service.id().to_owned(),
                selected == Some(service),
            );
        }
        l.set_selected_changed_callback(Some(Rc::new(|id: &String| {
            let service = Service::from_id(id);
            // (the list is still borrowed)
            window::defer(move || choose_source(service));
        })));
    }
    s.add_with_label(tr("MUSIC SOURCE"), list);
}

/// Selects a source, and asks for what it needs to play.
fn choose_source(service: Option<Service>) {
    streaming::select_source(service);
    let Some(service) = service else {
        return;
    };
    if service.needs_account() && streaming::account_name(service).is_none() {
        open_pairing(service);
    } else if service.playlist().is_empty() {
        open_playlists(service);
    }
}

/// A service's page.
pub(crate) fn open_service_page(service: Service) {
    let watch = move || {
        Some(hash(&(
            streaming::revision(),
            streaming::account_name(service),
            service.playlist(),
        )))
    };
    let page = LiveSettings::new(&service.name().to_uppercase(), watch, move |s| {
        build_service_page(s, service);
    });
    window::push_gui(gui_component::make(page));
}

fn build_service_page(s: &mut GuiSettings, service: Service) {
    let account = streaming::account_name(service);
    if service.needs_account() {
        s.add_group(tr("ACCOUNT"));
        if let Some(name) = &account {
            info(s, tr("LINKED AS"), name);
            s.add_entry(
                tr("UNLINK ACCOUNT"),
                false,
                Some(Rc::new(move || confirm_unlink(service))),
                false,
                false,
            );
        } else {
            s.add_sub_menu(tr("LINK ACCOUNT"), move || open_pairing(service));
        }
        if service == Service::Jellyfin && !service.uses_daemon() {
            add_certificate_switch(s, service);
        }
    }
    if account.is_some() || !service.needs_account() {
        s.add_group(tr("PLAYBACK"));
        let playlist = match (service.playlist(), streaming::playlist_name(service)) {
            (uri, _) if uri.is_empty() => tr("NONE").to_owned(),
            (_, name) if name.is_empty() => tr("SELECTED").to_owned(),
            (_, name) => name,
        };
        valued(s, tr("PLAYLIST"), &playlist, move || {
            open_playlists(service);
        });
    }
    if service == Service::Radio && !service.uses_daemon() {
        s.add_with_description(
            tr("YOUR OWN STATIONS"),
            &streaming::stations_file(),
            None,
            None,
            false,
            true,
        );
    }
}

/// ACCEPT ANY CERTIFICATE: the user's own server often has its own, and
/// none can be checked without the date.
fn add_certificate_switch(s: &mut GuiSettings, service: Service) {
    use crate::core::components::switch_component::SwitchComponent;

    let on = Account::load(service).get("insecure") == "1";
    let switch = gui_component::make(SwitchComponent::new(on));
    let state = switch.clone();
    switch
        .borrow_mut()
        .set_on_changed_callback(Some(Rc::new(move || {
            let state = state.clone();
            // (the switch is still borrowed)
            window::defer(move || {
                let mut account = Account::load(service);
                account.set(
                    "insecure",
                    if state.borrow().get_state() { "1" } else { "" },
                );
                if let Err(e) = account.save(service) {
                    log::error!("{}: {e}", service.name());
                }
            });
        })));
    s.add_with_label(tr("ACCEPT ANY CERTIFICATE"), switch);
}

fn confirm_unlink(service: Service) {
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(
        tr("UNLINK THIS ACCOUNT?"),
        move || {
            streaming::unlink(service);
            audio_manager::play_random_music(true);
        },
    )));
}

/// PLAYLIST: asks the service for its playlists, then lists them.
fn open_playlists(service: Service) {
    let client = Client::new();
    let call = client.clone();
    let loading = GuiLoading::new(
        tr("LOADING..."),
        move |_| streaming::playlists(service, &call),
        Some(Box::new(move |lists: Result<Vec<Playlist>>| match lists {
            Ok(lists) => show_playlists(service, lists),
            Err(StreamError::Interrupted) => {}
            Err(e) => message(error_text(&e)),
        })),
    )
    .with_cancel_action(move || client.close());
    window::push_gui(gui_component::make(loading));
}

fn show_playlists(service: Service, lists: Vec<Playlist>) {
    if lists.is_empty() {
        message(error_text(&StreamError::NothingToPlay));
        return;
    }
    let mut s = GuiSettings::new(tr("PLAYLIST"));
    let id = s.id();
    let current = service.playlist();
    for playlist in lists {
        let is_current = playlist.uri == current;
        let detail = if is_current {
            tr("SELECTED").to_owned()
        } else if playlist.length > 0 {
            playlist.length.to_string()
        } else {
            String::new()
        };
        let name = playlist.name.clone();
        let choose: Rc<dyn Fn()> = Rc::new(move || {
            gui_settings::delete_gui(id);
            let playlist = playlist.clone();
            window::defer(move || {
                streaming::set_playlist_name(service, &playlist.name);
                streaming::select_playlist(service, &playlist.uri);
            });
        });
        s.add_with_label_ex(
            &name,
            Some(menu_text(&detail, Alignment::Right)),
            is_current,
            Some(choose),
        );
    }
    window::push_gui(gui_component::make(s));
}

// Pairing --------------------------------------------------------------------

/// What the pairing window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pairing {
    Starting,
    Step(Step),
    Failed(StreamError),
}

/// A pairing going on: its thread ends when this is dropped.
struct PairingSession {
    id: u64,
    client: Arc<Client>,
    state: Pairing,
}

impl Drop for PairingSession {
    fn drop(&mut self) {
        self.client.close();
    }
}

thread_local! {
    /// The pairing of the window open (one at a time).
    static PAIRING: RefCell<Option<PairingSession>> = const { RefCell::new(None) };
    static NEXT_PAIRING: Cell<u64> = const { Cell::new(1) };
}

/// Starts (again) linking `service`, with what the user typed.
fn start_pairing(service: Service, details: Details) {
    let id = NEXT_PAIRING.replace(NEXT_PAIRING.get() + 1);
    let client = Client::new();
    let session = PairingSession {
        id,
        client: client.clone(),
        state: Pairing::Starting,
    };
    drop(PAIRING.replace(Some(session)));

    let ui = window::ui_thread();
    let post = move |state: Pairing| {
        ui.post(move || {
            PAIRING.with_borrow_mut(|p| {
                if let Some(p) = p.as_mut().filter(|p| p.id == id) {
                    p.state = state;
                }
            });
        });
    };
    // a thread of its own: it waits for minutes
    let spawned = std::thread::Builder::new()
        .name("music-pairing".to_owned())
        .stack_size(256 * 1024)
        .spawn(move || {
            let result = streaming::pair(service, &client, &details, &mut |step| {
                post(Pairing::Step(step));
            });
            post(match result {
                Ok(step) => Pairing::Step(step),
                Err(e) => Pairing::Failed(e),
            });
        });
    if let Err(e) = spawned {
        log::error!("Music pairing: {e}");
        PAIRING.set(None);
    }
}

fn pairing_state() -> Option<Pairing> {
    PAIRING.with_borrow(|p| p.as_ref().map(|p| p.state.clone()))
}

/// Links an account of `service`.
pub(crate) fn open_pairing(service: Service) {
    start_pairing(service, Details::default());
    let title = locale::fmt(tr("LINK {} ACCOUNT"), &[&service.name().to_uppercase()]);
    let watch = move || {
        let state = pairing_state()?;
        if let Pairing::Step(Step::Linked(_)) = &state {
            // the window closes, and what comes next opens
            PAIRING.set(None);
            window::defer(move || linked(service));
            return None;
        }
        Some(hash(&format!("{state:?}")))
    };
    let mut gui = LiveSettings::new(&title, watch, move |s| {
        if let Some(state) = pairing_state() {
            build_pairing(s, service, &state);
        }
    });
    gui.settings.on_finalize(|| PAIRING.set(None));
    window::push_gui(gui_component::make(gui));
}

/// The account is linked: a playlist is chosen, or the music starts.
fn linked(service: Service) {
    window::display_notification_message(tr("ACCOUNT LINKED"), -1);
    if streaming::selected() == Some(service) {
        streaming::retry();
        if service.playlist().is_empty() {
            open_playlists(service);
        } else {
            audio_manager::play_random_music(true);
        }
    }
}

fn build_pairing(s: &mut GuiSettings, service: Service, state: &Pairing) {
    let own_server = service == Service::Jellyfin;
    let ask_server = |s: &mut GuiSettings| {
        s.add_sub_menu(tr("ENTER THE SERVER'S ADDRESS"), move || {
            type_text(tr("SERVER"), false, move |server| {
                let server = server.to_owned();
                start_pairing(
                    service,
                    Details {
                        server,
                        ..Details::default()
                    },
                );
            });
        });
    };
    let ask_login = |s: &mut GuiSettings| {
        s.add_sub_menu(tr("SIGN IN WITH A PASSWORD"), move || {
            type_text(tr("USERNAME"), false, move |username| {
                let username = username.to_owned();
                type_text(tr("PASSWORD"), true, move |password| {
                    start_pairing(
                        service,
                        Details {
                            username: username.clone(),
                            password: password.to_owned(),
                            ..Details::default()
                        },
                    );
                });
            });
        });
    };
    let note = |s: &mut GuiSettings, text: &str| s.add_entry(text, false, None, false, false);
    match state {
        Pairing::Starting => note(s, tr("STARTING THE SERVICE...")),
        Pairing::Step(Step::Code { url, code }) => {
            s.add_with_description(tr("OPEN THIS ADDRESS"), url, None, None, false, true);
            info(s, tr("AND ENTER THE CODE"), code);
            note(s, tr("WAITING FOR APPROVAL..."));
            if own_server {
                ask_login(s);
                ask_server(s);
            }
        }
        Pairing::Step(Step::Server(why)) => {
            note(s, tr(why));
            ask_server(s);
        }
        Pairing::Step(Step::Login(why)) => {
            note(s, tr(why));
            ask_login(s);
            ask_server(s);
        }
        Pairing::Step(Step::Linked(_)) => {}
        Pairing::Failed(e) => {
            note(s, error_text(e));
            s.add_entry(
                tr("TRY AGAIN"),
                false,
                Some(Rc::new(move || start_pairing(service, Details::default()))),
                false,
                false,
            );
            if own_server {
                ask_server(s);
                if !service.uses_daemon() {
                    add_certificate_switch(s, service);
                }
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: what the user types, in order.
    static TYPED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// A text entry; `ok` gets a text that is not empty.
fn type_text(title: &str, password: bool, ok: impl Fn(&str) + 'static) {
    #[cfg(test)]
    if let Some(text) = TYPED.with_borrow_mut(|t| (!t.is_empty()).then(|| t.remove(0))) {
        ok(text);
        return;
    }
    let ok = Rc::new(move |text: &str| {
        if !text.is_empty() {
            ok(text);
        }
    });
    window::push_gui(gui_component::make(
        GuiTextEditPopup::new(title, "", ok, false).with_password(password),
    ));
}

// Music player ---------------------------------------------------------------

/// The MUSIC PLAYER window: what plays, from the local files or a network
/// source, and its controls.
pub fn open_music_player() {
    let watch = || {
        let info = audio_manager::music_info();
        Some(hash(&(
            info.name(),
            info.buffering(),
            info.album,
            info.playing,
            info.paused,
            streaming::selected(),
        )))
    };
    window::push_gui(gui_component::make(LiveSettings::new(
        tr("MUSIC PLAYER"),
        watch,
        build_player,
    )));
}

/// What plays, and its state and source.
fn now_playing(playing: &streaming::Info) -> (String, String) {
    let state = if playing.paused {
        tr("PAUSED")
    } else if playing.buffering() {
        tr("LOADING...")
    } else if playing.playing {
        tr("NOW PLAYING")
    } else {
        tr("NOTHING IS PLAYING")
    };
    let name = playing.name();
    let mut about = match playing.service {
        Some(service) => service.name().to_owned(),
        None => tr("LOCAL FILES").to_owned(),
    };
    if !playing.album.is_empty() {
        about = format!("{} - {about}", playing.album);
    }
    if name.is_empty() {
        (state.to_owned(), about)
    } else {
        (name, format!("{state} - {about}"))
    }
}

fn build_player(s: &mut GuiSettings) {
    let playing = audio_manager::music_info();
    let (title, description) = now_playing(&playing);
    s.add_with_description(&title, &description, None, None, false, true);

    let mut control = |label: &str, action: fn()| {
        s.add_entry(label, false, Some(Rc::new(action)), false, false);
    };
    let pause = if playing.paused || !(playing.playing || playing.buffering()) {
        tr("PLAY")
    } else {
        tr("PAUSE")
    };
    control(pause, audio_manager::toggle_pause);
    control(tr("NEXT TRACK"), audio_manager::next_song);
    control(tr("PREVIOUS TRACK"), audio_manager::previous_song);
    if !streaming::services().is_empty() {
        add_source_list(s);
    }
    super::gui_favorite_music_selector::add_music_volume_row(s);
}

#[cfg(test)]
mod tests;
