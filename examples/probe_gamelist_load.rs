//! Board probe of the start-up study (`docs/research/startup-large-library.md`,
//! lever 2): what loading one system costs, its folder scan alone
//! (`IgnoreGamelist`) and with its `gamelist.xml`, in the process that
//! does it (no display, no theme).
//!
//! ```sh
//! probe_gamelist_load HOME ROM_FOLDER EXTENSION [RUNS]
//! ```
//!
//! `HOME` holds an `.emulationstation` folder (its `es_settings.cfg`, if
//! any, is read: use a scratch home); `ROM_FOLDER` is the system's folder,
//! `EXTENSION` its games' (`.nes`). Prints the median of `RUNS` (9) loads
//! of each kind in milliseconds, and per game in microseconds. Run it on
//! the DE10-Nano with MiSTerStation stopped (the folder's listing and the
//! gamelist come from the page cache after the first run):
//!
//! ```sh
//! CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
//!   --target armv7-unknown-linux-musleabihf --no-default-features \
//!   --example probe_gamelist_load
//! ```

use std::rc::Rc;
use std::time::Instant;

use misterstation::app::platform_id;
use misterstation::app::system_data::{SystemData, SystemEnvironmentData};
use misterstation::core::settings;
use misterstation::core::utils::file_system_util;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Loads the system once; returns the time in milliseconds and its games.
fn load(folder: &str, extension: &str) -> (f64, usize) {
    let env = Rc::new(SystemEnvironmentData {
        start_path: folder.to_owned(),
        search_extensions: vec![extension.to_owned()],
        launch_command: "true".to_owned(),
        platform_ids: vec![platform_id::get_platform_id("nes")],
        mister: None,
        roots: Vec::new(),
    });
    let t = Instant::now();
    let system = SystemData::new("probe", "Probe", env, "probe", false);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let games = system.get_root_folder().get_children().len();
    (ms, games)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: {} HOME ROM_FOLDER EXTENSION [RUNS]", args[0]);
        std::process::exit(2);
    }
    let runs: usize = args.get(4).and_then(|r| r.parse().ok()).unwrap_or(9);
    file_system_util::set_home_path(&args[1]);
    // the gamelist is only read, never written back
    settings::set_string("SaveGamelistsMode", "never");
    // warm the caches once
    load(&args[2], &args[3]);
    for ignore in [true, false] {
        settings::set_bool("IgnoreGamelist", ignore);
        let mut times = Vec::new();
        let mut games = 0;
        for _ in 0..runs {
            let (ms, n) = load(&args[2], &args[3]);
            times.push(ms);
            games = n;
        }
        let ms = median(times);
        println!(
            "{}: {games} games, {ms:.1} ms, {:.1} us a game",
            if ignore {
                "scan only"
            } else {
                "scan and gamelist"
            },
            ms * 1000.0 / f64::from(u32::try_from(games.max(1)).unwrap_or(u32::MAX))
        );
    }
}
