//! NETWORK SETTINGS of a Batocera installation (Batocera's
//! `openNetworkSettings`): the address and the Internet status, the
//! network indicator, the host name, and Wi-Fi through `batocera-wifi`
//! (its network, picked from the scanned ones ([`GuiWifi`]) or typed, its
//! key and country in `batocera.conf`; or several networks, with a
//! `batocera-wifi` that keeps them: [`super::wifi_networks`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::super::super::gui_settings::{self, GuiSettings};
use super::wifi_networks;
use crate::app::api_system::{self, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_wifi::GuiWifi;
use crate::core::components::menu_theme::menu_text;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::resources::font::Alignment;
use crate::core::{system_conf, window};

thread_local! {
    /// The INTERNET STATUS rows waiting for their pings, by request.
    static STATUS_ROWS: RefCell<Vec<(u64, Weak<RefCell<TextComponent>>)>> =
        const { RefCell::new(Vec::new()) };
    /// The last request made.
    static STATUS_REQUEST: Cell<u64> = const { Cell::new(0) };
}

/// Fills `row` with Batocera's INTERNET STATUS once `ping()` answers on a
/// thread of its own; the row is left as it is when the menu was closed.
fn show_internet_status(row: &Rc<RefCell<TextComponent>>) {
    let request = STATUS_REQUEST.with(|r| {
        r.set(r.get() + 1);
        r.get()
    });
    STATUS_ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        rows.retain(|(_, w)| w.strong_count() > 0);
        rows.push((request, Rc::downgrade(row)));
    });
    let ui = window::ui_thread();
    let job = runner::carry(move || {
        let connected = api_system::ping();
        ui.post(move || internet_status_known(request, connected));
    });
    if let Err(e) = runner::spawn("network-status", job) {
        log::error!("Could not check the Internet status: {e}");
        internet_status_known(request, false);
    }
}

/// The pings of request `request` answered: its row (if still shown)
/// says so.
fn internet_status_known(request: u64, connected: bool) {
    let row = STATUS_ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        let at = rows.iter().position(|(r, _)| *r == request)?;
        rows.swap_remove(at).1.upgrade()
    });
    if let Some(row) = row {
        row.borrow_mut().set_text(if connected {
            tr("CONNECTED")
        } else {
            tr("NOT CONNECTED")
        });
    }
}

/// `openWifiSettings`: the network picker, as the editor of an SSID.
pub(super) fn picker() -> gui_settings::CustomEditor {
    Rc::new(|title, data, onsave| {
        window::push_gui(gui_component::make(GuiWifi::new(title, data, onsave)));
    })
}

/// `openNetworkSettings(selectWifiEnable)`.
pub(in super::super) fn open_network_settings(select_wifi_enable: bool) {
    let base_wifi_enabled = system_conf::get_bool("wifi.enabled", false);

    let mut s = GuiSettings::new(tr("NETWORK SETTINGS"));
    s.add_group(tr("INFORMATION"));

    s.add_with_label(
        tr("IP ADDRESS"),
        menu_text(&api_system::get_ip_address(), Alignment::start()),
    );

    // Not in Batocera (air-gap rule): the pings run in the background
    // (Batocera waits for them, up to 6 s without an uplink); the status
    // shows once they answer
    let status = menu_text("...", Alignment::start());
    s.add_with_label(tr("INTERNET STATUS"), status.clone());
    show_internet_status(&status);

    // Network Indicator
    s.add_switch(
        tr("SHOW NETWORK INDICATOR"),
        "",
        "ShowNetworkIndicator",
        true,
        Some(Rc::new(crate::core::components::window_overlays::refresh)),
    );

    s.add_group(tr("SETTINGS"));

    // Hostname
    s.add_input_text_config_row(tr("HOSTNAME"), "system.hostname", false, false, None);

    // Wifi enable
    let enable_wifi = gui_component::make(SwitchComponent::new(false));
    enable_wifi.borrow_mut().set_state(base_wifi_enabled);
    s.add_with_label_ex(
        tr("ENABLE WIFI"),
        Some(enable_wifi.clone()),
        select_wifi_enable,
        None,
    );

    // window, title, settingstring,
    let base_ssid = system_conf::get("wifi.ssid");
    let base_key = system_conf::get("wifi.key");
    let base_country = system_conf::get("wifi.country");
    let saves_networks = api_system::wifi_saves_networks();
    let base_others = if saves_networks {
        wifi_networks::other_networks()
    } else {
        Vec::new()
    };

    if base_wifi_enabled {
        if saves_networks {
            s.add_sub_menu(tr("WI-FI NETWORKS"), wifi_networks::open_wifi_networks);
        } else {
            s.add_input_text_config_row(tr("WIFI SSID"), "wifi.ssid", false, false, Some(picker()));
            s.add_input_text_config_row(tr("WIFI KEY"), "wifi.key", true, false, None);
        }

        add_country_row(&mut s, &base_country);
    }

    let switch = enable_wifi.clone();
    s.add_save_func(move || {
        let wifi_enabled = switch.borrow().get_state();
        system_conf::set_bool("wifi.enabled", wifi_enabled);

        if wifi_enabled {
            let new_ssid = system_conf::get("wifi.ssid");
            let new_key = system_conf::get("wifi.key");
            let new_country = system_conf::get("wifi.country");
            if saves_networks {
                if !base_wifi_enabled || base_country != new_country {
                    enable_saved_wifi(new_ssid, new_key, new_country);
                } else if base_ssid != new_ssid
                    || base_key != new_key
                    || base_others != wifi_networks::other_networks()
                {
                    configure_wifi();
                }
                return;
            }
            if base_ssid != new_ssid
                || base_key != new_key
                || base_country != new_country
                || !base_wifi_enabled
            {
                let message = if api_system::enable_wifi(&new_ssid, &new_key, &new_country) {
                    tr("WIFI ENABLED")
                } else {
                    tr("WIFI CONFIGURATION ERROR")
                };
                window::push_gui(gui_component::make(GuiMsgBox::new(message)));
            }
        } else if base_wifi_enabled {
            api_system::disable_wifi();
        }
    });

    // the switch applies at once and the menu is rebuilt with (or without)
    // the Wi-Fi rows
    let id = s.id();
    let weak = Rc::downgrade(&enable_wifi);
    enable_wifi
        .borrow_mut()
        .set_on_changed_callback(Some(Rc::new(move || {
            let weak = weak.clone();
            window::defer(move || {
                if let Some(switch) = weak.upgrade() {
                    let state = switch.borrow().get_state();
                    on_wifi_switched(id, state, base_wifi_enabled);
                }
            });
        })));

    window::push_gui(gui_component::make(s));
}

/// Batocera's WIFI COUNTRY option.
fn add_country_row(s: &mut GuiSettings, base_country: &str) {
    let country = OptionListComponent::<String>::new(tr("WIFI COUNTRY"), false);
    {
        let mut c = country.borrow_mut();
        c.add(tr("N/A"), String::new(), base_country.is_empty());
        for (code, name) in COUNTRY_CODES {
            c.add(name, (*code).to_owned(), base_country == *code);
        }
        if !c.has_selection() {
            c.select_first_item();
        }
    }
    s.add_with_label(tr("WIFI COUNTRY"), country.clone());
    s.add_save_func(move || {
        system_conf::set("wifi.country", &country.borrow().get_selected());
    });
}

/// Turns Wi-Fi on with the saved networks, behind the busy popup (the
/// script waits up to 10 s for an address), and says whether it worked.
fn enable_saved_wifi(ssid: String, key: String, country: String) {
    // the script provisions the network manager from the saved file
    system_conf::save();
    let job = runner::carry(move || api_system::enable_wifi(&ssid, &key, &country));
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| job(),
        Some(Box::new(|enabled: bool| {
            let message = if enabled {
                tr("WIFI ENABLED")
            } else {
                tr("WIFI CONFIGURATION ERROR")
            };
            window::push_gui(gui_component::make(GuiMsgBox::new(message)));
        })),
    )));
}

/// `configureWifi()` on a thread of its own: nothing waits for it, a
/// failure is logged.
fn configure_wifi() {
    system_conf::save();
    let job = runner::carry(|| {
        api_system::configure_wifi();
    });
    if let Err(e) = runner::spawn("wifi-configure", job) {
        log::error!("Could not configure the Wi-Fi networks: {e}");
    }
}

/// `enable_wifi->setOnChangedCallback`: when the switch differs from the
/// state the menu opened with, Wi-Fi is turned on (with the stored
/// network) or off at once, and the menu opens again, its cursor on the
/// switch (the closing menu saves first, which finds the state applied).
fn on_wifi_switched(id: ComponentId, wifi_enabled: bool, base_wifi_enabled: bool) {
    if wifi_enabled == base_wifi_enabled {
        return;
    }
    system_conf::set_bool("wifi.enabled", wifi_enabled);
    if wifi_enabled {
        api_system::enable_wifi(
            &system_conf::get("wifi.ssid"),
            &system_conf::get("wifi.key"),
            &system_conf::get("wifi.country"),
        );
    } else {
        api_system::disable_wifi();
    }
    // `delete s`
    gui_settings::delete_gui(id);
    open_network_settings(true);
}

/// ISO 3166-1 alpha-2 country codes and names (Batocera's
/// `getCountryCodes`).
const COUNTRY_CODES: &[(&str, &str)] = &[
    ("AF", "Afghanistan"),
    ("AX", "Åland Islands"),
    ("AL", "Albania"),
    ("DZ", "Algeria"),
    ("AS", "American Samoa"),
    ("AD", "Andorra"),
    ("AO", "Angola"),
    ("AI", "Anguilla"),
    ("AQ", "Antarctica"),
    ("AG", "Antigua and Barbuda"),
    ("AR", "Argentina"),
    ("AM", "Armenia"),
    ("AW", "Aruba"),
    ("AU", "Australia"),
    ("AT", "Austria"),
    ("AZ", "Azerbaijan"),
    ("BS", "Bahamas"),
    ("BH", "Bahrain"),
    ("BD", "Bangladesh"),
    ("BB", "Barbados"),
    ("BY", "Belarus"),
    ("BE", "Belgium"),
    ("BZ", "Belize"),
    ("BJ", "Benin"),
    ("BM", "Bermuda"),
    ("BT", "Bhutan"),
    ("BO", "Bolivia"),
    ("BQ", "Bonaire, Sint Eustatius and Saba"),
    ("BA", "Bosnia and Herzegovina"),
    ("BW", "Botswana"),
    ("BV", "Bouvet Island"),
    ("BR", "Brazil"),
    ("IO", "British Indian Ocean Territory"),
    ("BN", "Brunei Darussalam"),
    ("BG", "Bulgaria"),
    ("BF", "Burkina Faso"),
    ("BI", "Burundi"),
    ("CV", "Cabo Verde"),
    ("KH", "Cambodia"),
    ("CM", "Cameroon"),
    ("CA", "Canada"),
    ("KY", "Cayman Islands"),
    ("CF", "Central African Republic"),
    ("TD", "Chad"),
    ("CL", "Chile"),
    ("CN", "China"),
    ("CX", "Christmas Island"),
    ("CC", "Cocos (Keeling) Islands"),
    ("CO", "Colombia"),
    ("KM", "Comoros"),
    ("CG", "Congo"),
    ("CD", "Congo, Democratic Republic of the"),
    ("CK", "Cook Islands"),
    ("CR", "Costa Rica"),
    ("CI", "Côte d'Ivoire"),
    ("HR", "Croatia"),
    ("CU", "Cuba"),
    ("CW", "Curaçao"),
    ("CY", "Cyprus"),
    ("CZ", "Czechia"),
    ("DK", "Denmark"),
    ("DJ", "Djibouti"),
    ("DM", "Dominica"),
    ("DO", "Dominican Republic"),
    ("EC", "Ecuador"),
    ("EG", "Egypt"),
    ("SV", "El Salvador"),
    ("GQ", "Equatorial Guinea"),
    ("ER", "Eritrea"),
    ("EE", "Estonia"),
    ("SZ", "Eswatini"),
    ("ET", "Ethiopia"),
    ("FK", "Falkland Islands (Malvinas)"),
    ("FO", "Faroe Islands"),
    ("FJ", "Fiji"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GF", "French Guiana"),
    ("PF", "French Polynesia"),
    ("TF", "French Southern Territories"),
    ("GA", "Gabon"),
    ("GM", "Gambia"),
    ("GE", "Georgia"),
    ("DE", "Germany"),
    ("GH", "Ghana"),
    ("GI", "Gibraltar"),
    ("GR", "Greece"),
    ("GL", "Greenland"),
    ("GD", "Grenada"),
    ("GP", "Guadeloupe"),
    ("GU", "Guam"),
    ("GT", "Guatemala"),
    ("GG", "Guernsey"),
    ("GN", "Guinea"),
    ("GW", "Guinea-Bissau"),
    ("GY", "Guyana"),
    ("HT", "Haiti"),
    ("HM", "Heard Island and McDonald Islands"),
    ("VA", "Holy See"),
    ("HN", "Honduras"),
    ("HK", "Hong Kong"),
    ("HU", "Hungary"),
    ("IS", "Iceland"),
    ("IN", "India"),
    ("ID", "Indonesia"),
    ("IR", "Iran"),
    ("IQ", "Iraq"),
    ("IE", "Ireland"),
    ("IM", "Isle of Man"),
    ("IL", "Israel"),
    ("IT", "Italy"),
    ("JM", "Jamaica"),
    ("JP", "Japan"),
    ("JE", "Jersey"),
    ("JO", "Jordan"),
    ("KZ", "Kazakhstan"),
    ("KE", "Kenya"),
    ("KI", "Kiribati"),
    ("KP", "Korea, Democratic People's Republic of"),
    ("KR", "Korea, Republic of"),
    ("KW", "Kuwait"),
    ("KG", "Kyrgyzstan"),
    ("LA", "Lao People's Democratic Republic"),
    ("LV", "Latvia"),
    ("LB", "Lebanon"),
    ("LS", "Lesotho"),
    ("LR", "Liberia"),
    ("LY", "Libya"),
    ("LI", "Liechtenstein"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("MO", "Macao"),
    ("MG", "Madagascar"),
    ("MW", "Malawi"),
    ("MY", "Malaysia"),
    ("MV", "Maldives"),
    ("ML", "Mali"),
    ("MT", "Malta"),
    ("MH", "Marshall Islands"),
    ("MQ", "Martinique"),
    ("MR", "Mauritania"),
    ("MU", "Mauritius"),
    ("YT", "Mayotte"),
    ("MX", "Mexico"),
    ("FM", "Micronesia"),
    ("MD", "Moldova"),
    ("MC", "Monaco"),
    ("MN", "Mongolia"),
    ("ME", "Montenegro"),
    ("MS", "Montserrat"),
    ("MA", "Morocco"),
    ("MZ", "Mozambique"),
    ("MM", "Myanmar"),
    ("NA", "Namibia"),
    ("NR", "Nauru"),
    ("NP", "Nepal"),
    ("NL", "Netherlands"),
    ("NC", "New Caledonia"),
    ("NZ", "New Zealand"),
    ("NI", "Nicaragua"),
    ("NE", "Niger"),
    ("NG", "Nigeria"),
    ("NU", "Niue"),
    ("NF", "Norfolk Island"),
    ("MK", "North Macedonia"),
    ("MP", "Northern Mariana Islands"),
    ("NO", "Norway"),
    ("OM", "Oman"),
    ("PK", "Pakistan"),
    ("PW", "Palau"),
    ("PS", "Palestine, State of"),
    ("PA", "Panama"),
    ("PG", "Papua New Guinea"),
    ("PY", "Paraguay"),
    ("PE", "Peru"),
    ("PH", "Philippines"),
    ("PN", "Pitcairn"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("PR", "Puerto Rico"),
    ("QA", "Qatar"),
    ("RE", "Réunion"),
    ("RO", "Romania"),
    ("RU", "Russian Federation"),
    ("RW", "Rwanda"),
    ("BL", "Saint Barthélemy"),
    ("SH", "Saint Helena, Ascension and Tristan da Cunha"),
    ("KN", "Saint Kitts and Nevis"),
    ("LC", "Saint Lucia"),
    ("MF", "Saint Martin (French part)"),
    ("PM", "Saint Pierre and Miquelon"),
    ("VC", "Saint Vincent and the Grenadines"),
    ("WS", "Samoa"),
    ("SM", "San Marino"),
    ("ST", "Sao Tome and Principe"),
    ("SA", "Saudi Arabia"),
    ("SN", "Senegal"),
    ("RS", "Serbia"),
    ("SC", "Seychelles"),
    ("SL", "Sierra Leone"),
    ("SG", "Singapore"),
    ("SX", "Sint Maarten (Dutch part)"),
    ("SK", "Slovakia"),
    ("SI", "Slovenia"),
    ("SB", "Solomon Islands"),
    ("SO", "Somalia"),
    ("ZA", "South Africa"),
    ("GS", "South Georgia and the South Sandwich Islands"),
    ("SS", "South Sudan"),
    ("ES", "Spain"),
    ("LK", "Sri Lanka"),
    ("SD", "Sudan"),
    ("SR", "Suriname"),
    ("SJ", "Svalbard and Jan Mayen"),
    ("SE", "Sweden"),
    ("CH", "Switzerland"),
    ("SY", "Syrian Arab Republic"),
    ("TW", "Taiwan"),
    ("TJ", "Tajikistan"),
    ("TZ", "Tanzania"),
    ("TH", "Thailand"),
    ("TL", "Timor-Leste"),
    ("TG", "Togo"),
    ("TK", "Tokelau"),
    ("TO", "Tonga"),
    ("TT", "Trinidad and Tobago"),
    ("TN", "Tunisia"),
    ("TR", "Turkey"),
    ("TM", "Turkmenistan"),
    ("TC", "Turks and Caicos Islands"),
    ("TV", "Tuvalu"),
    ("UG", "Uganda"),
    ("UA", "Ukraine"),
    ("AE", "United Arab Emirates"),
    ("GB", "United Kingdom"),
    ("US", "United States of America"),
    ("UM", "United States Minor Outlying Islands"),
    ("UY", "Uruguay"),
    ("UZ", "Uzbekistan"),
    ("VU", "Vanuatu"),
    ("VE", "Venezuela"),
    ("VN", "Viet Nam"),
    ("VG", "Virgin Islands (British)"),
    ("VI", "Virgin Islands (U.S.)"),
    ("WF", "Wallis and Futuna"),
    ("EH", "Western Sahara"),
    ("YE", "Yemen"),
    ("ZM", "Zambia"),
    ("ZW", "Zimbabwe"),
];
