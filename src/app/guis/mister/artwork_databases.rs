//! OPTIONAL DATABASES > GAME ARTWORK DATABASES (MiSTerStation addition,
//! Degauss parity): the MiSTer Game Artwork Databases Update_All offers
//! in *Extra Content > Game Artwork DBs*, read by the MiSTer Artwork
//! scraper. One row per system and pack (BOXES, with their style: 2D
//! boxes, 3D boxes or a screenshot in a TV frame; SCREENSHOTS; TITLE
//! SCREENS), INSTALLED or NOT INSTALLED: A adds the database where and as
//! Update_All writes it (`[chipster6502/artworkdb-<system>]`,
//! `-screenshots`, `-titles`, in its `downloader_chipster6502_artworkdb.ini`
//! next to `downloader.ini`), or removes it, after a confirmation, so that
//! a pack enabled in either tool shows in the other (`update::ini_edit`,
//! `update::ua_store`); START
//! UPDATE then installs the pictures under `docs/`, with its progress,
//! and fails at once without a network. Without one, the `docs` folder
//! copied to the SD card or a USB drive is read as it is (see
//! `scrapers::mister_artwork_scraper`).
//!
//! The style picker starts from the style Update_All would give the pack
//! (its saved style for it, else its default style, else 2D boxes:
//! `update::ua_store::artwork_styles`); an installed pack's row shows
//! the style of its `db_url`, and A removes it.
//!
//! Cost: nothing until opened; opening reads `downloader.ini` and its
//! drop-ins on the background worker, as OPTIONAL DATABASES, and
//! Update_All's store (a few kilobytes) for its saved styles.

use std::sync::Arc;

use super::optional_databases::{self, Listing, Row};
use super::system_screen::{self, Loaded};
use super::updates::UpdatesBackend;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::update::catalog::PackPlace;
use crate::app::mister::system::update::ini_edit::Place;
use crate::app::scrapers::mister_artwork_scraper::{
    BOX_STYLES, Pack, PackSystem, SYSTEMS, database, style_of,
};
use crate::core::locale::{n_, tr};
use crate::core::utils::string_util::to_upper;

/// The screen's title.
const TITLE: &str = n_("GAME ARTWORK DATABASES");

/// The label of a box style (Update_All's).
fn style_label(style: &str) -> &'static str {
    match style {
        "box3d" => tr("3D BOXES"),
        "mixrbv2" => tr("BOX + SCREENSHOT"),
        _ => tr("2D BOXES"),
    }
}

/// The group of a pack.
fn pack_label(pack: Pack) -> &'static str {
    match pack {
        Pack::Boxes => tr("BOXES"),
        Pack::Screenshots => tr("SCREENSHOTS"),
        Pack::Titles => tr("TITLE SCREENS"),
    }
}

/// Opens GAME ARTWORK DATABASES on `backend`.
pub fn open(backend: Arc<dyn UpdatesBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr(TITLE),
        move || Listing {
            box_styles: load.box_styles(),
            ..load.optional_databases()
        },
        move |s, listing, screen| build(s, &backend, &listing, screen),
    );
}

/// A row's value: NOT INSTALLED, or INSTALLED (the boxes' style).
fn value(pack: Pack, listed: Option<&PackPlace>) -> String {
    match listed {
        None => tr("NOT INSTALLED").to_owned(),
        Some(p) if pack == Pack::Boxes => style_label(style_of(&p.db_url)).to_owned(),
        Some(_) => tr("INSTALLED").to_owned(),
    }
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    listing: &Listing,
    screen: &Loaded<Listing>,
) {
    system_screen::add_info(
        s,
        tr("WITHOUT A NETWORK"),
        tr(
            "COPY A DOCS FOLDER OF THE DATABASES TO THE SD CARD OR A USB DRIVE: THE MISTER ARTWORK SCRAPER READS IT AS IT IS.",
        ),
        "",
    );
    let packs = match &listing.places {
        Ok(p) => &p.packs,
        Err(e) => {
            system_screen::add_info(s, tr("DOWNLOADER.INI"), &to_upper(e), "");
            return;
        }
    };
    for pack in Pack::ALL {
        s.add_group(pack_label(pack));
        for system in SYSTEMS {
            let (id, _) = database(system, pack, BOX_STYLES[0]);
            let listed = packs.iter().find(|p| p.id.eq_ignore_ascii_case(&id));
            let place = listed.map_or(Place::Absent, |p| p.place.clone());
            let backend = backend.clone();
            let screen = screen.clone();
            let system = *system;
            let style = listing.box_styles.style_for(&id);
            system_screen::add_action(
                s,
                &to_upper(system.title),
                "",
                &value(pack, listed),
                move || choose(&backend, &screen, &system, pack, &place, style),
            );
        }
    }
}

/// A system's pack was selected: add it (the boxes in the style picked,
/// `style` first), or remove it.
fn choose(
    backend: &Arc<dyn UpdatesBackend>,
    screen: &Loaded<Listing>,
    system: &PackSystem,
    pack: Pack,
    place: &Place,
    style: &'static str,
) {
    if optional_databases::refused_while_running() {
        return;
    }
    let title = format!("{} ({})", to_upper(system.title), pack_label(pack));
    if *place != Place::Absent || pack != Pack::Boxes {
        let (section, db_url) = database(system, pack, BOX_STYLES[0]);
        let row = Row {
            section,
            db_url,
            title,
            requires: String::new(),
            place: place.clone(),
        };
        optional_databases::choose(backend, screen, &row);
        return;
    }
    let choices = BOX_STYLES
        .iter()
        .map(|style| (style_label(style).to_owned(), (*style).to_owned()))
        .collect();
    let backend = backend.clone();
    let screen = screen.clone();
    let system = *system;
    system_screen::pick(tr("STYLE"), choices, style, move |style| {
        let (section, db_url) = database(&system, Pack::Boxes, &style);
        optional_databases::confirm_add(&backend, &screen, &section, &db_url, &title, "");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::update::catalog::PackPlace;

    #[test]
    fn values_name_the_installed_style() {
        let listed = PackPlace {
            id: "chipster6502/artworkdb-snes".into(),
            db_url: "https://raw.githubusercontent.com/chipster6502/artworkdb-nintendo-consoles/db/snes_box3d.json.zip".into(),
            place: Place::Main,
        };
        assert_eq!(value(Pack::Boxes, None), "NOT INSTALLED");
        assert_eq!(value(Pack::Boxes, Some(&listed)), "3D BOXES");
        assert_eq!(value(Pack::Titles, Some(&listed)), "INSTALLED");
        assert_eq!(style_label("mixrbv2"), "BOX + SCREENSHOT");
        assert_eq!(style_label("box2d"), "2D BOXES");
        assert_eq!(pack_label(Pack::Screenshots), "SCREENSHOTS");
    }
}
