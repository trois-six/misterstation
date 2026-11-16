use std::cell::RefCell;

use super::*;
use crate::app::api_system::runner;
use crate::app::guis::gui_settings::test_util::Env;
use crate::app::guis::mister::system_screen::test_util::{back, press_button, top_message};
use crate::app::guis::test_util::ext::{log, take_log};

/// The fake of `ext`: the reload logged in the shared GUI test log.
pub(crate) mod ext {
    pub fn reload_all_games() {
        super::log("reload".to_owned());
    }
}

thread_local! {
    static TOASTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What the main loop does with posted work, the notifications kept.
fn pump() {
    if let Some(mut posted) = window::take_posted() {
        window::process_posted_functions(&mut posted);
        for (message, _) in posted.messages.drain(..) {
            TOASTS.with_borrow_mut(|t| t.push(message));
        }
    }
    window::flush_deferred();
}

fn pump_until(done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "timed out"
        );
        pump();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn take_toasts() -> Vec<String> {
    TOASTS.with_borrow_mut(std::mem::take)
}

fn top_buttons() -> Vec<String> {
    let top = window::peek_gui().unwrap();
    let b = top.borrow();
    let m = b.as_any().downcast_ref::<GuiMsgBox>().unwrap();
    m.buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect()
}

/// A Batocera installation's requests, the script runner faked (the
/// worker threads use this thread's fake).
fn batocera() -> Env {
    let env = Env::new();
    runner::reset();
    runner::share();
    take_log();
    env
}

/// Whether the queue is done, the reload included.
fn idle() -> bool {
    !is_processing()
}

const MERGE: &str = "REQUEST_MERGE:sda1:SanDisk Ultra:29.8G:/media/GAMES:SanDisk_Ultra_4C530001";

#[test]
fn events_are_parsed_as_batocera_does() {
    assert_eq!(
        parse_event(MERGE),
        Some(Request::Merge(MergeRequest {
            device: "sda1".into(),
            model: "SanDisk Ultra".into(),
            size: "29.8G".into(),
            mount: "/media/GAMES".into(),
            id: Some("SanDisk_Ultra_4C530001".into()),
        }))
    );
    // no id (empty or missing): the YES / NO box
    for line in [
        "REQUEST_MERGE:sda1:Generic Drive:1T:/media/sda1:",
        "REQUEST_MERGE:sda1:Generic Drive:1T:/media/sda1",
    ] {
        let Some(Request::Merge(m)) = parse_event(line) else {
            panic!("{line}");
        };
        assert_eq!(m.id, None);
    }
    // Batocera quirk kept: an id holding a `:` is cut there
    let Some(Request::Merge(m)) = parse_event(&format!("{MERGE}:0")) else {
        panic!();
    };
    assert_eq!(m.id.as_deref(), Some("SanDisk_Ultra_4C530001"));
    // a trailing line break is ignored
    assert_eq!(parse_event(&format!("{MERGE}\n")), parse_event(MERGE));
    // too few fields, unknown or empty events: nothing
    assert_eq!(parse_event("REQUEST_MERGE:sda1:M:1G"), None);
    assert_eq!(parse_event("REQUEST_FORMAT"), None);
    assert_eq!(parse_event("NOTIFY:Drive Ignored"), None);
    assert_eq!(parse_event(""), None);

    assert_eq!(
        parse_event("REQUEST_FORMAT:sdb:Kingston DataTraveler:57.7G:Kingston_DT_0001"),
        Some(Request::Format(FormatRequest {
            device: "sdb".into(),
            model: "Kingston DataTraveler".into(),
            size: "57.7G".into(),
            id: Some("Kingston_DT_0001".into()),
            disk: "sdb".into(),
            bytes: 0,
        }))
    );
    // the disk alone: model and size N/A, no id
    let Some(Request::Format(f)) = parse_event("REQUEST_FORMAT:sdc") else {
        panic!();
    };
    assert_eq!((f.model.as_str(), f.size.as_str(), f.id), ("", "", None));
}

#[test]
fn merge_runs_the_script_then_reloads() {
    let _env = batocera();
    on_event(MERGE);
    assert_eq!(
        top_message().unwrap(),
        "GAME DRIVE DETECTED\n\nDEVICE: sda1\nMODEL: SanDisk Ultra\nSIZE: 29.8G\n\
         MOUNT: /media/GAMES\n\nMerge games from this drive partition now?\n\
         (This will also apply on future boots)"
    );
    assert_eq!(
        top_buttons(),
        [
            "NO, IGNORE THIS TIME",
            "NO, IGNORE FOREVER",
            "YES, MERGE DRIVE"
        ]
    );
    press_button("YES, MERGE DRIVE");
    pump_until(idle);
    // the notifications posted by the last answer
    pump();
    assert_eq!(
        runner::take_commands(),
        ["batocera-storage-manager merge '/media/GAMES'"]
    );
    assert_eq!(take_log(), ["reload"]);
    assert_eq!(
        take_toasts(),
        [
            "Merge requested... Please wait.",
            "Reloaded the games list..."
        ]
    );
    assert!(top_message().is_none());
    stop();
}

#[test]
fn a_failed_merge_and_the_two_button_box() {
    let _env = batocera();
    runner::set_code("batocera-storage-manager merge '/media/sda1'", 1);
    on_event("REQUEST_MERGE:sda1:Generic Drive:1T:/media/sda1:");
    assert_eq!(top_buttons(), ["YES", "NO"]);
    press_button("YES");
    pump_until(|| top_message().is_some_and(|m| m.starts_with("MERGE FAILED")));
    assert_eq!(
        top_message().unwrap(),
        "MERGE FAILED\nPlease check the logs."
    );
    assert!(take_log().is_empty());
    press_button("OK");
    // Batocera: the reload happens anyway (needReload was set)
    assert_eq!(take_log(), ["reload"]);
    assert!(idle());
    stop();
}

#[test]
fn the_queue_ignore_forever_and_ignore_this_time() {
    let env = batocera();
    on_event(MERGE);
    // arriving while a box is shown: waits for it
    on_event("REQUEST_FORMAT:sdb::57.7G:Kingston_DT_0001");
    on_event("REQUEST_MERGE:sdc1:Generic Drive:8G:/media/sdc1:X");
    on_event("NOTIFY:not a request");
    assert!(top_message().unwrap().starts_with("GAME DRIVE DETECTED"));
    press_button("NO, IGNORE FOREVER");
    pump_until(|| top_message().is_some_and(|m| m.starts_with("NEW DRIVE")));
    assert_eq!(
        runner::take_commands(),
        ["batocera-storage-manager ignore 'SanDisk_Ultra_4C530001'"]
    );
    assert_eq!(take_toasts(), ["Adding drive to ignore list..."]);
    assert_eq!(
        top_message().unwrap(),
        "NEW DRIVE DETECTED\n\nDEVICE: sdb\nMODEL: N/A\nSIZE: 57.7G\n\n\
         Format and prepare this drive for game storage?\n(ALL EXISTING DATA WILL BE ERASED)"
    );
    press_button("NO, IGNORE THIS TIME");
    assert!(top_message().unwrap().contains("DEVICE: sdc1"));
    // B: this time only (Batocera pressed YES, MERGE DRIVE)
    back(&env);
    assert!(top_message().is_none());
    assert!(idle());
    pump();
    // nothing run, nothing to reload
    assert!(runner::take_commands().is_empty());
    assert!(take_log().is_empty());
    stop();
}

/// Batocera bug fixed (Q-6): a full reload deletes the box shown without
/// a button; the queue goes on instead of waiting for the session's end.
#[test]
fn a_box_removed_without_an_answer_goes_on_with_the_queue() {
    let _env = batocera();
    on_event(MERGE);
    on_event("REQUEST_MERGE:sdc1:Generic Drive:8G:/media/sdc1:X");
    assert!(top_message().unwrap().starts_with("GAME DRIVE DETECTED"));
    // what `delete_guis_above_view_controller` does
    window::remove_gui(window::peek_gui_id().unwrap());
    assert!(is_processing());
    pump();
    assert!(top_message().unwrap().contains("DEVICE: sdc1"));
    // an answered box goes on once only
    on_event("REQUEST_MERGE:sdd1:Other Drive:8G:/media/sdd1:Y");
    press_button("NO, IGNORE THIS TIME");
    pump();
    assert!(top_message().unwrap().contains("DEVICE: sdd1"));
    assert!(is_processing());
    press_button("NO, IGNORE THIS TIME");
    pump();
    assert!(top_message().is_none());
    assert!(idle());
    assert!(runner::take_commands().is_empty());
    stop();
}

#[test]
fn format_and_merge_after_are_you_sure() {
    let _env = batocera();
    system_conf::set("system.external_disk_format", "ext4");
    on_event("REQUEST_FORMAT:sdb:Kingston DataTraveler:57.7G:Kingston_DT_0001");
    assert_eq!(
        top_buttons(),
        [
            "NO, IGNORE THIS TIME",
            "NO, IGNORE FOREVER",
            "YES, FORMAT & MERGE"
        ]
    );
    press_button("YES, FORMAT & MERGE");
    assert_eq!(top_message().unwrap(), "ARE YOU SURE?");
    assert_eq!(top_buttons(), ["NO", "YES"]);
    press_button("YES");
    pump_until(idle);
    // the notifications posted by the last answer
    pump();
    // the script formats, mounts and merges; Batocera reloads after it
    assert_eq!(
        runner::take_commands(),
        ["batocera-storage-manager format 'sdb' 'ext4'"]
    );
    assert_eq!(take_log(), ["reload"]);
    assert_eq!(
        take_toasts(),
        ["Starting format process...", "Reloaded the games list..."]
    );
    stop();
}

#[test]
fn format_btrfs_by_default_failed_and_declined() {
    let _env = batocera();
    runner::set_code("batocera-storage-manager format 'sdb' 'btrfs'", 1);
    on_event("REQUEST_FORMAT:sdb");
    assert_eq!(top_buttons(), ["NO, IGNORE", "YES, FORMAT & MERGE"]);
    press_button("YES, FORMAT & MERGE");
    press_button("YES");
    pump_until(|| top_message().is_some_and(|m| m.starts_with("FORMAT FAILED")));
    assert_eq!(
        runner::take_commands(),
        ["batocera-storage-manager format 'sdb' 'btrfs'"]
    );
    press_button("OK");
    assert_eq!(take_log(), ["reload"]);

    // ARE YOU SURE? NO: nothing runs
    on_event("REQUEST_FORMAT:sdb");
    press_button("YES, FORMAT & MERGE");
    press_button("NO");
    assert!(idle());
    assert!(top_message().is_none());
    assert!(runner::take_commands().is_empty());
    assert!(take_log().is_empty());
    stop();
}

#[test]
fn nothing_exists_before_the_first_event() {
    let _env = batocera();
    assert!(STATE.with_borrow(Option::is_none));
    on_event("NOTIFY:Drive Ejected");
    assert!(STATE.with_borrow(Option::is_none));
    assert!(window::peek_gui().is_none() || top_message().is_none());
}
