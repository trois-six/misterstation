//! CREATE A SUPPORT FILE (SYSTEM SETTINGS > INFORMATION): Batocera's entry
//! on MiSTer, on [`support`](crate::app::mister::system::support): a
//! question, the archive made on the background worker, then where it is.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::system_screen;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::services::Host;
use crate::app::mister::system::support;
use crate::core::locale::tr;

/// Makes the file, giving its path or why it failed.
pub type Create = Arc<dyn Fn() -> Result<PathBuf, String> + Send + Sync>;

/// Adds the entry to INFORMATION.
pub fn add_row(s: &mut GuiSettings) {
    add_row_with(
        s,
        Arc::new(|| {
            // what this session logged is what the report is about
            crate::core::log::flush();
            support::create(&Host::system(), Path::new(&crate::core::paths::user_es()))
                .map_err(|e| e.to_string())
        }),
    );
}

fn add_row_with(s: &mut GuiSettings, create: Create) {
    system_screen::add_action(
        s,
        tr("CREATE A SUPPORT FILE"),
        tr("THE LOGS AND THE SETTINGS, WITHOUT YOUR PASSWORDS, FOR A BUG REPORT"),
        "",
        move || {
            let create = create.clone();
            system_screen::confirm(
                tr("CREATE A SUPPORT FILE?"),
                tr("YES"),
                tr("NO"),
                move || {
                    let create = create.clone();
                    system_screen::busy(tr("PLEASE WAIT"), move || create(), done);
                },
            );
        },
    );
}

fn done(result: Result<PathBuf, String>) {
    match result {
        Ok(path) => {
            system_screen::message_fmt(tr("SUPPORT FILE CREATED:\n{}"), &path.display());
        }
        Err(e) => {
            log::error!("support file: {e}");
            system_screen::message_fmt(tr("SUPPORT FILE CREATION FAILED:\n{}"), &e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::core::gui_component;
    use crate::core::window;

    fn create_with(result: Result<PathBuf, String>) -> Option<String> {
        let env = Env::new();
        let mut s = GuiSettings::new("INFORMATION");
        add_row_with(&mut s, Arc::new(move || result.clone()));
        window::push_gui(gui_component::make(s));
        let gui = wait_for_menu("INFORMATION");
        select(&env, &gui, "CREATE A SUPPORT FILE");
        press_button("YES");
        pump_until(|| top_message().is_some_and(|m| m.contains("SUPPORT FILE CREAT")));
        top_message()
    }

    #[test]
    fn says_where_the_file_is() {
        assert_eq!(
            create_with(Ok("/media/fat/x.zip".into())).as_deref(),
            Some("SUPPORT FILE CREATED:\n/media/fat/x.zip")
        );
    }

    #[test]
    fn says_why_it_failed() {
        assert_eq!(
            create_with(Err("full".into())).as_deref(),
            Some("SUPPORT FILE CREATION FAILED:\nfull")
        );
    }
}
