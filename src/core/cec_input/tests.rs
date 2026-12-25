//! Characterization tests of the `CECInput` port: ES's name tables (a
//! static copy of `CECInput.cpp`'s switches, compared with libCEC's
//! `cectypes.h` when the `cec` feature provides it), the singleton, and
//! with `cec` the FFI layouts and the no-adapter path.

#![allow(unsafe_code)]

use super::*;

/// `getAlertTypeString`'s cases: libCEC constant, its value here, ES's name.
#[cfg(feature = "cec")]
const ALERTS: &[(&str, u32, &str)] = {
    use super::alert as c;
    &[
        (
            "CEC_ALERT_SERVICE_DEVICE",
            c::SERVICE_DEVICE,
            "Service-Device",
        ),
        (
            "CEC_ALERT_CONNECTION_LOST",
            c::CONNECTION_LOST,
            "Connection-Lost",
        ),
        (
            "CEC_ALERT_PERMISSION_ERROR",
            c::PERMISSION_ERROR,
            "Permission-Error",
        ),
        ("CEC_ALERT_PORT_BUSY", c::PORT_BUSY, "Port-Busy"),
        (
            "CEC_ALERT_PHYSICAL_ADDRESS_ERROR",
            c::PHYSICAL_ADDRESS_ERROR,
            "Physical-Address-Error",
        ),
        (
            "CEC_ALERT_TV_POLL_FAILED",
            c::TV_POLL_FAILED,
            "TV-Poll-Failed",
        ),
    ]
};

/// `getOpCodeString`'s cases.
#[cfg(feature = "cec")]
const OPCODES: &[(&str, u32, &str)] = {
    use super::opcode as c;
    &[
        (
            "CEC_OPCODE_ACTIVE_SOURCE",
            c::ACTIVE_SOURCE,
            "Active-Source",
        ),
        (
            "CEC_OPCODE_IMAGE_VIEW_ON",
            c::IMAGE_VIEW_ON,
            "Image-View-On",
        ),
        ("CEC_OPCODE_TEXT_VIEW_ON", c::TEXT_VIEW_ON, "Text-View-On"),
        (
            "CEC_OPCODE_INACTIVE_SOURCE",
            c::INACTIVE_SOURCE,
            "Inactive-Source",
        ),
        (
            "CEC_OPCODE_REQUEST_ACTIVE_SOURCE",
            c::REQUEST_ACTIVE_SOURCE,
            "Request-Active-Source",
        ),
        (
            "CEC_OPCODE_ROUTING_CHANGE",
            c::ROUTING_CHANGE,
            "Routing-Change",
        ),
        (
            "CEC_OPCODE_ROUTING_INFORMATION",
            c::ROUTING_INFORMATION,
            "Routing-Information",
        ),
        (
            "CEC_OPCODE_SET_STREAM_PATH",
            c::SET_STREAM_PATH,
            "Set-Stream-Path",
        ),
        ("CEC_OPCODE_STANDBY", c::STANDBY, "Standby"),
        ("CEC_OPCODE_RECORD_OFF", c::RECORD_OFF, "Record-Off"),
        ("CEC_OPCODE_RECORD_ON", c::RECORD_ON, "Record-On"),
        (
            "CEC_OPCODE_RECORD_STATUS",
            c::RECORD_STATUS,
            "Record-Status",
        ),
        (
            "CEC_OPCODE_RECORD_TV_SCREEN",
            c::RECORD_TV_SCREEN,
            "Record-TV-Screen",
        ),
        (
            "CEC_OPCODE_CLEAR_ANALOGUE_TIMER",
            c::CLEAR_ANALOGUE_TIMER,
            "Clear-Analogue-Timer",
        ),
        (
            "CEC_OPCODE_CLEAR_DIGITAL_TIMER",
            c::CLEAR_DIGITAL_TIMER,
            "Clear-Digital-Timer",
        ),
        (
            "CEC_OPCODE_CLEAR_EXTERNAL_TIMER",
            c::CLEAR_EXTERNAL_TIMER,
            "Clear-External-Timer",
        ),
        (
            "CEC_OPCODE_SET_ANALOGUE_TIMER",
            c::SET_ANALOGUE_TIMER,
            "Set-Analogue-Timer",
        ),
        (
            "CEC_OPCODE_SET_DIGITAL_TIMER",
            c::SET_DIGITAL_TIMER,
            "Set-Digital-Timer",
        ),
        (
            "CEC_OPCODE_SET_EXTERNAL_TIMER",
            c::SET_EXTERNAL_TIMER,
            "Set-External-Timer",
        ),
        (
            "CEC_OPCODE_SET_TIMER_PROGRAM_TITLE",
            c::SET_TIMER_PROGRAM_TITLE,
            "Set-Timer-Program-Title",
        ),
        (
            "CEC_OPCODE_TIMER_CLEARED_STATUS",
            c::TIMER_CLEARED_STATUS,
            "Timer-Cleared-Status",
        ),
        ("CEC_OPCODE_TIMER_STATUS", c::TIMER_STATUS, "Timer-Status"),
        ("CEC_OPCODE_CEC_VERSION", c::CEC_VERSION, "CEC-Version"),
        (
            "CEC_OPCODE_GET_CEC_VERSION",
            c::GET_CEC_VERSION,
            "Get-CEC-Version",
        ),
        (
            "CEC_OPCODE_GIVE_PHYSICAL_ADDRESS",
            c::GIVE_PHYSICAL_ADDRESS,
            "Give-Physical-Address",
        ),
        (
            "CEC_OPCODE_GET_MENU_LANGUAGE",
            c::GET_MENU_LANGUAGE,
            "Get-Menu-Language",
        ),
        (
            "CEC_OPCODE_REPORT_PHYSICAL_ADDRESS",
            c::REPORT_PHYSICAL_ADDRESS,
            "Report-Physical-Address",
        ),
        (
            "CEC_OPCODE_SET_MENU_LANGUAGE",
            c::SET_MENU_LANGUAGE,
            "Set-Menu-Language",
        ),
        ("CEC_OPCODE_DECK_CONTROL", c::DECK_CONTROL, "Deck-Control"),
        ("CEC_OPCODE_DECK_STATUS", c::DECK_STATUS, "Deck-Status"),
        (
            "CEC_OPCODE_GIVE_DECK_STATUS",
            c::GIVE_DECK_STATUS,
            "Give-Deck-Status",
        ),
        ("CEC_OPCODE_PLAY", c::PLAY, "Play"),
        (
            "CEC_OPCODE_GIVE_TUNER_DEVICE_STATUS",
            c::GIVE_TUNER_DEVICE_STATUS,
            "Give-Tuner-Device-Status",
        ),
        (
            "CEC_OPCODE_SELECT_ANALOGUE_SERVICE",
            c::SELECT_ANALOGUE_SERVICE,
            "Select-Analogue-Service",
        ),
        (
            "CEC_OPCODE_SELECT_DIGITAL_SERVICE",
            c::SELECT_DIGITAL_SERVICE,
            "Select-Digital-Service",
        ),
        (
            "CEC_OPCODE_TUNER_DEVICE_STATUS",
            c::TUNER_DEVICE_STATUS,
            "Tuner-Device-Status",
        ),
        (
            "CEC_OPCODE_TUNER_STEP_DECREMENT",
            c::TUNER_STEP_DECREMENT,
            "Tuner-Step-Decrement",
        ),
        (
            "CEC_OPCODE_TUNER_STEP_INCREMENT",
            c::TUNER_STEP_INCREMENT,
            "Tuner-Step-Increment",
        ),
        (
            "CEC_OPCODE_DEVICE_VENDOR_ID",
            c::DEVICE_VENDOR_ID,
            "Device-Vendor-ID",
        ),
        (
            "CEC_OPCODE_GIVE_DEVICE_VENDOR_ID",
            c::GIVE_DEVICE_VENDOR_ID,
            "Give-Device-Vendor-ID",
        ),
        (
            "CEC_OPCODE_VENDOR_COMMAND",
            c::VENDOR_COMMAND,
            "Vendor-Command",
        ),
        (
            "CEC_OPCODE_VENDOR_COMMAND_WITH_ID",
            c::VENDOR_COMMAND_WITH_ID,
            "Vendor-Command-With-ID",
        ),
        (
            "CEC_OPCODE_VENDOR_REMOTE_BUTTON_DOWN",
            c::VENDOR_REMOTE_BUTTON_DOWN,
            "Vendor-Remote-Button-Down",
        ),
        (
            "CEC_OPCODE_VENDOR_REMOTE_BUTTON_UP",
            c::VENDOR_REMOTE_BUTTON_UP,
            "Vendor-Remote-Button-Up",
        ),
        (
            "CEC_OPCODE_SET_OSD_STRING",
            c::SET_OSD_STRING,
            "Set-OSD-String",
        ),
        (
            "CEC_OPCODE_GIVE_OSD_NAME",
            c::GIVE_OSD_NAME,
            "Give-OSD-Name",
        ),
        ("CEC_OPCODE_SET_OSD_NAME", c::SET_OSD_NAME, "Set-OSD-Name"),
        ("CEC_OPCODE_MENU_REQUEST", c::MENU_REQUEST, "Menu-Request"),
        ("CEC_OPCODE_MENU_STATUS", c::MENU_STATUS, "Menu-Status"),
        (
            "CEC_OPCODE_USER_CONTROL_PRESSED",
            c::USER_CONTROL_PRESSED,
            "User-Control-Pressed",
        ),
        (
            "CEC_OPCODE_USER_CONTROL_RELEASE",
            c::USER_CONTROL_RELEASE,
            "User-Control-Release",
        ),
        (
            "CEC_OPCODE_GIVE_DEVICE_POWER_STATUS",
            c::GIVE_DEVICE_POWER_STATUS,
            "Give-Device-Power-Status",
        ),
        (
            "CEC_OPCODE_REPORT_POWER_STATUS",
            c::REPORT_POWER_STATUS,
            "Report-Power-Status",
        ),
        (
            "CEC_OPCODE_FEATURE_ABORT",
            c::FEATURE_ABORT,
            "Feature-Abort",
        ),
        ("CEC_OPCODE_ABORT", c::ABORT, "Abort"),
        (
            "CEC_OPCODE_GIVE_AUDIO_STATUS",
            c::GIVE_AUDIO_STATUS,
            "Give-Audio-Status",
        ),
        (
            "CEC_OPCODE_GIVE_SYSTEM_AUDIO_MODE_STATUS",
            c::GIVE_SYSTEM_AUDIO_MODE_STATUS,
            "Give-System-Audio-Mode-Status",
        ),
        (
            "CEC_OPCODE_REPORT_AUDIO_STATUS",
            c::REPORT_AUDIO_STATUS,
            "Report-Audio-Status",
        ),
        (
            "CEC_OPCODE_SET_SYSTEM_AUDIO_MODE",
            c::SET_SYSTEM_AUDIO_MODE,
            "Set-System-Audio-Mode",
        ),
        (
            "CEC_OPCODE_SYSTEM_AUDIO_MODE_REQUEST",
            c::SYSTEM_AUDIO_MODE_REQUEST,
            "System-Audio-Mode-Request",
        ),
        (
            "CEC_OPCODE_SYSTEM_AUDIO_MODE_STATUS",
            c::SYSTEM_AUDIO_MODE_STATUS,
            "System-Audio-Mode-Status",
        ),
        (
            "CEC_OPCODE_SET_AUDIO_RATE",
            c::SET_AUDIO_RATE,
            "Set-Audio-Rate",
        ),
        ("CEC_OPCODE_START_ARC", c::START_ARC, "Start-Arc"),
        (
            "CEC_OPCODE_REPORT_ARC_STARTED",
            c::REPORT_ARC_STARTED,
            "Report-Arc-Started",
        ),
        (
            "CEC_OPCODE_REPORT_ARC_ENDED",
            c::REPORT_ARC_ENDED,
            "Report-Arc-Ended",
        ),
        (
            "CEC_OPCODE_REQUEST_ARC_START",
            c::REQUEST_ARC_START,
            "Request-Arc-Start",
        ),
        (
            "CEC_OPCODE_REQUEST_ARC_END",
            c::REQUEST_ARC_END,
            "Request-Arc-End",
        ),
        ("CEC_OPCODE_END_ARC", c::END_ARC, "End-Arc"),
        ("CEC_OPCODE_CDC", c::CDC, "CDC"),
        ("CEC_OPCODE_NONE", c::NONE, "None"),
    ]
};

/// `getKeyCodeString`'s cases.
const KEY_CODES: &[(&str, u32, &str)] = {
    use super::user_control_code as c;
    &[
        ("CEC_USER_CONTROL_CODE_SELECT", c::SELECT, "Select"),
        ("CEC_USER_CONTROL_CODE_UP", c::UP, "Up"),
        ("CEC_USER_CONTROL_CODE_DOWN", c::DOWN, "Down"),
        ("CEC_USER_CONTROL_CODE_LEFT", c::LEFT, "Left"),
        ("CEC_USER_CONTROL_CODE_RIGHT", c::RIGHT, "Right"),
        ("CEC_USER_CONTROL_CODE_RIGHT_UP", c::RIGHT_UP, "Right-Up"),
        (
            "CEC_USER_CONTROL_CODE_RIGHT_DOWN",
            c::RIGHT_DOWN,
            "Right-Down",
        ),
        ("CEC_USER_CONTROL_CODE_LEFT_UP", c::LEFT_UP, "Left-Up"),
        ("CEC_USER_CONTROL_CODE_LEFT_DOWN", c::LEFT_DOWN, "Left-Down"),
        ("CEC_USER_CONTROL_CODE_ROOT_MENU", c::ROOT_MENU, "Root-Menu"),
        (
            "CEC_USER_CONTROL_CODE_SETUP_MENU",
            c::SETUP_MENU,
            "Setup-Menu",
        ),
        (
            "CEC_USER_CONTROL_CODE_CONTENTS_MENU",
            c::CONTENTS_MENU,
            "Contents-Menu",
        ),
        (
            "CEC_USER_CONTROL_CODE_FAVORITE_MENU",
            c::FAVORITE_MENU,
            "Favorite-Menu",
        ),
        ("CEC_USER_CONTROL_CODE_EXIT", c::EXIT, "Exit"),
        ("CEC_USER_CONTROL_CODE_TOP_MENU", c::TOP_MENU, "Top-Menu"),
        ("CEC_USER_CONTROL_CODE_DVD_MENU", c::DVD_MENU, "DVD-Menu"),
        (
            "CEC_USER_CONTROL_CODE_NUMBER_ENTRY_MODE",
            c::NUMBER_ENTRY_MODE,
            "Number-Entry-Mode",
        ),
        ("CEC_USER_CONTROL_CODE_NUMBER11", c::NUMBER11, "Number11"),
        ("CEC_USER_CONTROL_CODE_NUMBER12", c::NUMBER12, "Number12"),
        ("CEC_USER_CONTROL_CODE_NUMBER0", c::NUMBER0, "Number0"),
        ("CEC_USER_CONTROL_CODE_NUMBER1", c::NUMBER1, "Number1"),
        ("CEC_USER_CONTROL_CODE_NUMBER2", c::NUMBER2, "Number2"),
        ("CEC_USER_CONTROL_CODE_NUMBER3", c::NUMBER3, "Number3"),
        ("CEC_USER_CONTROL_CODE_NUMBER4", c::NUMBER4, "Number4"),
        ("CEC_USER_CONTROL_CODE_NUMBER5", c::NUMBER5, "Number5"),
        ("CEC_USER_CONTROL_CODE_NUMBER6", c::NUMBER6, "Number6"),
        ("CEC_USER_CONTROL_CODE_NUMBER7", c::NUMBER7, "Number7"),
        ("CEC_USER_CONTROL_CODE_NUMBER8", c::NUMBER8, "Number8"),
        ("CEC_USER_CONTROL_CODE_NUMBER9", c::NUMBER9, "Number9"),
        ("CEC_USER_CONTROL_CODE_DOT", c::DOT, "Dot"),
        ("CEC_USER_CONTROL_CODE_ENTER", c::ENTER, "Enter"),
        ("CEC_USER_CONTROL_CODE_CLEAR", c::CLEAR, "Clear"),
        (
            "CEC_USER_CONTROL_CODE_NEXT_FAVORITE",
            c::NEXT_FAVORITE,
            "Next-Favorite",
        ),
        (
            "CEC_USER_CONTROL_CODE_CHANNEL_UP",
            c::CHANNEL_UP,
            "Channel-Up",
        ),
        (
            "CEC_USER_CONTROL_CODE_CHANNEL_DOWN",
            c::CHANNEL_DOWN,
            "Channel-Down",
        ),
        (
            "CEC_USER_CONTROL_CODE_PREVIOUS_CHANNEL",
            c::PREVIOUS_CHANNEL,
            "Previous-Channel",
        ),
        (
            "CEC_USER_CONTROL_CODE_SOUND_SELECT",
            c::SOUND_SELECT,
            "Sound-Select",
        ),
        (
            "CEC_USER_CONTROL_CODE_INPUT_SELECT",
            c::INPUT_SELECT,
            "Input-Select",
        ),
        (
            "CEC_USER_CONTROL_CODE_DISPLAY_INFORMATION",
            c::DISPLAY_INFORMATION,
            "Display-Information",
        ),
        ("CEC_USER_CONTROL_CODE_HELP", c::HELP, "Help"),
        ("CEC_USER_CONTROL_CODE_PAGE_UP", c::PAGE_UP, "Page-Up"),
        ("CEC_USER_CONTROL_CODE_PAGE_DOWN", c::PAGE_DOWN, "Page-Down"),
        ("CEC_USER_CONTROL_CODE_POWER", c::POWER, "Power"),
        ("CEC_USER_CONTROL_CODE_VOLUME_UP", c::VOLUME_UP, "Volume-Up"),
        (
            "CEC_USER_CONTROL_CODE_VOLUME_DOWN",
            c::VOLUME_DOWN,
            "Volume-Down",
        ),
        ("CEC_USER_CONTROL_CODE_MUTE", c::MUTE, "Mute"),
        ("CEC_USER_CONTROL_CODE_PLAY", c::PLAY, "Play"),
        ("CEC_USER_CONTROL_CODE_STOP", c::STOP, "Stop"),
        ("CEC_USER_CONTROL_CODE_PAUSE", c::PAUSE, "Pause"),
        ("CEC_USER_CONTROL_CODE_RECORD", c::RECORD, "Record"),
        ("CEC_USER_CONTROL_CODE_REWIND", c::REWIND, "Rewind"),
        (
            "CEC_USER_CONTROL_CODE_FAST_FORWARD",
            c::FAST_FORWARD,
            "Fast-Forward",
        ),
        ("CEC_USER_CONTROL_CODE_EJECT", c::EJECT, "Eject"),
        ("CEC_USER_CONTROL_CODE_FORWARD", c::FORWARD, "Forward"),
        ("CEC_USER_CONTROL_CODE_BACKWARD", c::BACKWARD, "Backward"),
        (
            "CEC_USER_CONTROL_CODE_STOP_RECORD",
            c::STOP_RECORD,
            "Stop-Record",
        ),
        (
            "CEC_USER_CONTROL_CODE_PAUSE_RECORD",
            c::PAUSE_RECORD,
            "Pause-Record",
        ),
        ("CEC_USER_CONTROL_CODE_ANGLE", c::ANGLE, "Angle"),
        (
            "CEC_USER_CONTROL_CODE_SUB_PICTURE",
            c::SUB_PICTURE,
            "Sub-Picture",
        ),
        (
            "CEC_USER_CONTROL_CODE_VIDEO_ON_DEMAND",
            c::VIDEO_ON_DEMAND,
            "Video-On-Demand",
        ),
        (
            "CEC_USER_CONTROL_CODE_ELECTRONIC_PROGRAM_GUIDE",
            c::ELECTRONIC_PROGRAM_GUIDE,
            "Electronic-Program-Guide",
        ),
        (
            "CEC_USER_CONTROL_CODE_TIMER_PROGRAMMING",
            c::TIMER_PROGRAMMING,
            "Timer-Programming",
        ),
        (
            "CEC_USER_CONTROL_CODE_INITIAL_CONFIGURATION",
            c::INITIAL_CONFIGURATION,
            "Initial-Configuration",
        ),
        (
            "CEC_USER_CONTROL_CODE_SELECT_BROADCAST_TYPE",
            c::SELECT_BROADCAST_TYPE,
            "Select-Broadcast-Type",
        ),
        (
            "CEC_USER_CONTROL_CODE_SELECT_SOUND_PRESENTATION",
            c::SELECT_SOUND_PRESENTATION,
            "Select-Sound-Presentation",
        ),
        (
            "CEC_USER_CONTROL_CODE_PLAY_FUNCTION",
            c::PLAY_FUNCTION,
            "Play-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_PAUSE_PLAY_FUNCTION",
            c::PAUSE_PLAY_FUNCTION,
            "Pause-Play-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_RECORD_FUNCTION",
            c::RECORD_FUNCTION,
            "Record-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_PAUSE_RECORD_FUNCTION",
            c::PAUSE_RECORD_FUNCTION,
            "Pause-Record-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_STOP_FUNCTION",
            c::STOP_FUNCTION,
            "Stop-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_MUTE_FUNCTION",
            c::MUTE_FUNCTION,
            "Mute-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_RESTORE_VOLUME_FUNCTION",
            c::RESTORE_VOLUME_FUNCTION,
            "Restore-Volume-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_TUNE_FUNCTION",
            c::TUNE_FUNCTION,
            "Tune-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_SELECT_MEDIA_FUNCTION",
            c::SELECT_MEDIA_FUNCTION,
            "Select-Media-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_SELECT_AV_INPUT_FUNCTION",
            c::SELECT_AV_INPUT_FUNCTION,
            "Select-AV-Input-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_SELECT_AUDIO_INPUT_FUNCTION",
            c::SELECT_AUDIO_INPUT_FUNCTION,
            "Select-Audio-Input-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_POWER_TOGGLE_FUNCTION",
            c::POWER_TOGGLE_FUNCTION,
            "Power-Toggle-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_POWER_OFF_FUNCTION",
            c::POWER_OFF_FUNCTION,
            "Power-Off-Function",
        ),
        (
            "CEC_USER_CONTROL_CODE_POWER_ON_FUNCTION",
            c::POWER_ON_FUNCTION,
            "Power-On-Function",
        ),
        ("CEC_USER_CONTROL_CODE_F1_BLUE", c::F1_BLUE, "F1-Blue"),
        ("CEC_USER_CONTROL_CODE_F2_RED", c::F2_RED, "F2-Red"),
        ("CEC_USER_CONTROL_CODE_F3_GREEN", c::F3_GREEN, "F3-Green"),
        ("CEC_USER_CONTROL_CODE_F4_YELLOW", c::F4_YELLOW, "F4-Yellow"),
        ("CEC_USER_CONTROL_CODE_F5", c::F5, "F5"),
        ("CEC_USER_CONTROL_CODE_DATA", c::DATA, "Data"),
        ("CEC_USER_CONTROL_CODE_AN_RETURN", c::AN_RETURN, "AN-Return"),
        (
            "CEC_USER_CONTROL_CODE_AN_CHANNELS_LIST",
            c::AN_CHANNELS_LIST,
            "AN-Channels-List",
        ),
    ]
};

/// How many values in `0..=0x1FF` a name function does not call `Unknown`.
fn named_count(f: fn(u32) -> String) -> usize {
    (0..=0x1FF).filter(|&v| f(v) != "Unknown").count()
}

#[test]
fn init_deinit_toggle_the_singleton() {
    assert!(!is_initialized());
    init();
    init();
    assert!(is_initialized());
    deinit();
    assert!(!is_initialized());
    deinit();
    assert!(!is_initialized());
    assert!(!is_open());
}

#[test]
fn key_code_strings_are_es_names() {
    for &(name, value, es) in KEY_CODES {
        assert_eq!(get_key_code_string(value), es, "{name}");
    }
    // nothing else has a name: reserved codes, MAX's duplicate, UNKNOWN
    assert_eq!(named_count(get_key_code_string), KEY_CODES.len());
    assert_eq!(get_key_code_string(0x0E), "Unknown");
    assert_eq!(get_key_code_string(user_control_code::UNKNOWN), "Unknown");
    // getCECButtonName(-1): the int becomes an unsigned int
    assert_eq!(get_key_code_string(-1i32 as u32), "Unknown");
}

#[cfg(feature = "cec")]
#[test]
fn alert_and_op_code_strings_are_es_names() {
    for &(name, value, es) in ALERTS {
        assert_eq!(get_alert_type_string(value), es, "{name}");
    }
    assert_eq!(named_count(get_alert_type_string), ALERTS.len());
    for &(name, value, es) in OPCODES {
        assert_eq!(get_op_code_string(value), es, "{name}");
    }
    assert_eq!(named_count(get_op_code_string), OPCODES.len());
    // CEC 1.4 opcodes ES has no case for
    assert_eq!(
        get_op_code_string(opcode::REPORT_SHORT_AUDIO_DESCRIPTORS),
        "Unknown"
    );
    assert_eq!(
        get_op_code_string(opcode::REQUEST_SHORT_AUDIO_DESCRIPTORS),
        "Unknown"
    );
}

#[cfg(feature = "cec")]
mod with_libcec {
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::mem::{offset_of, size_of};

    use super::super::libcec::*;
    use super::*;

    /// `NAME = value` (or implicit) entries of `typedef enum <name> { ... }`
    /// in libCEC's `cectypes.h`.
    fn header_enum(name: &str) -> BTreeMap<String, i64> {
        let path = format!("{LIBCEC_INCLUDE_DIR}/cectypes.h");
        let text = std::fs::read_to_string(&path).unwrap();
        let start = text
            .find(&format!("typedef enum {name}\n"))
            .unwrap_or_else(|| panic!("enum {name} not in {path}"));
        let body = &text[start..];
        let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];

        let mut values = BTreeMap::new();
        let mut next = 0i64;
        for line in body.lines() {
            let line = line.split("//").next().unwrap();
            let line = line
                .split("/*")
                .next()
                .unwrap()
                .trim()
                .trim_end_matches(',');
            if line.is_empty() {
                continue;
            }
            let (ident, value) = match line.split_once('=') {
                Some((ident, value)) => {
                    let value = value.trim();
                    let value = if let Some(hex) = value
                        .strip_prefix("0x")
                        .or_else(|| value.strip_prefix("0X"))
                    {
                        i64::from_str_radix(hex, 16).unwrap()
                    } else {
                        value.parse().unwrap()
                    };
                    (ident.trim(), value)
                }
                None => (line, next),
            };
            values.insert(ident.to_owned(), value);
            next = value + 1;
        }
        values
    }

    /// Every constant of the table has the header's value, and every
    /// constant of the header is in the table except `skip`.
    fn check_against_header(table: &[(&str, u32, &str)], name: &str, skip: &[&str]) {
        let header = header_enum(name);
        for &(constant, value, _) in table {
            assert_eq!(header.get(constant), Some(&i64::from(value)), "{constant}");
        }
        let missing: Vec<_> = header
            .keys()
            .filter(|k| !table.iter().any(|t| t.0 == k.as_str()) && !skip.contains(&k.as_str()))
            .collect();
        assert!(missing.is_empty(), "{name}: not named by ES: {missing:?}");
    }

    #[test]
    fn name_tables_match_libcec_header() {
        check_against_header(ALERTS, "libcec_alert", &[]);
        check_against_header(
            OPCODES,
            "cec_opcode",
            &[
                "CEC_OPCODE_REPORT_SHORT_AUDIO_DESCRIPTORS",
                "CEC_OPCODE_REQUEST_SHORT_AUDIO_DESCRIPTORS",
            ],
        );
        check_against_header(
            KEY_CODES,
            "cec_user_control_code",
            &["CEC_USER_CONTROL_CODE_MAX", "CEC_USER_CONTROL_CODE_UNKNOWN"],
        );

        let keys = header_enum("cec_user_control_code");
        assert_eq!(
            keys["CEC_USER_CONTROL_CODE_MAX"],
            i64::from(user_control_code::MAX)
        );
        assert_eq!(
            keys["CEC_USER_CONTROL_CODE_UNKNOWN"],
            i64::from(user_control_code::UNKNOWN)
        );
        let ops = header_enum("cec_opcode");
        for (name, value) in [
            (
                "CEC_OPCODE_REPORT_SHORT_AUDIO_DESCRIPTORS",
                opcode::REPORT_SHORT_AUDIO_DESCRIPTORS,
            ),
            (
                "CEC_OPCODE_REQUEST_SHORT_AUDIO_DESCRIPTORS",
                opcode::REQUEST_SHORT_AUDIO_DESCRIPTORS,
            ),
        ] {
            assert_eq!(ops[name], i64::from(value));
        }
        let types = header_enum("cec_device_type");
        assert_eq!(
            types["CEC_DEVICE_TYPE_RESERVED"],
            i64::from(CEC_DEVICE_TYPE_RESERVED)
        );
        assert_eq!(
            types["CEC_DEVICE_TYPE_PLAYBACK_DEVICE"],
            i64::from(CEC_DEVICE_TYPE_PLAYBACK_DEVICE)
        );
    }

    /// Compiles a C program against the installed headers that prints the
    /// size and offsets of every structure of the FFI, and compares.
    #[test]
    fn ffi_layouts_match_libcec_header() {
        let mut fields: Vec<(&str, &str, usize)> = vec![
            ("cec_log_message", "", size_of::<cec_log_message>()),
            (
                "cec_log_message",
                "message",
                offset_of!(cec_log_message, message),
            ),
            (
                "cec_log_message",
                "level",
                offset_of!(cec_log_message, level),
            ),
            ("cec_log_message", "time", offset_of!(cec_log_message, time)),
            ("cec_keypress", "", size_of::<cec_keypress>()),
            ("cec_keypress", "keycode", offset_of!(cec_keypress, keycode)),
            (
                "cec_keypress",
                "duration",
                offset_of!(cec_keypress, duration),
            ),
            (
                "cec_adapter_descriptor",
                "",
                size_of::<cec_adapter_descriptor>(),
            ),
            (
                "cec_adapter_descriptor",
                "strComPath",
                offset_of!(cec_adapter_descriptor, strComPath),
            ),
            (
                "cec_adapter_descriptor",
                "strComName",
                offset_of!(cec_adapter_descriptor, strComName),
            ),
            (
                "cec_adapter_descriptor",
                "iFirmwareBuildDate",
                offset_of!(cec_adapter_descriptor, iFirmwareBuildDate),
            ),
            (
                "cec_adapter_descriptor",
                "adapterType",
                offset_of!(cec_adapter_descriptor, adapterType),
            ),
            ("cec_command", "", size_of::<cec_command>()),
            ("cec_command", "opcode", offset_of!(cec_command, opcode)),
            (
                "cec_command",
                "parameters",
                offset_of!(cec_command, parameters),
            ),
            (
                "cec_command",
                "transmit_timeout",
                offset_of!(cec_command, transmit_timeout),
            ),
            ("libcec_parameter", "", size_of::<libcec_parameter>()),
            (
                "libcec_parameter",
                "paramData",
                offset_of!(libcec_parameter, paramData),
            ),
            ("ICECCallbacks", "", size_of::<ICECCallbacks>()),
            (
                "ICECCallbacks",
                "logMessage",
                offset_of!(ICECCallbacks, logMessage),
            ),
            (
                "ICECCallbacks",
                "keyPress",
                offset_of!(ICECCallbacks, keyPress),
            ),
            (
                "ICECCallbacks",
                "commandReceived",
                offset_of!(ICECCallbacks, commandReceived),
            ),
            ("ICECCallbacks", "alert", offset_of!(ICECCallbacks, alert)),
            (
                "libcec_configuration",
                "",
                size_of::<libcec_configuration>(),
            ),
            (
                "libcec_configuration",
                "clientVersion",
                offset_of!(libcec_configuration, clientVersion),
            ),
            (
                "libcec_configuration",
                "strDeviceName",
                offset_of!(libcec_configuration, strDeviceName),
            ),
            (
                "libcec_configuration",
                "deviceTypes",
                offset_of!(libcec_configuration, deviceTypes),
            ),
            (
                "libcec_configuration",
                "iPhysicalAddress",
                offset_of!(libcec_configuration, iPhysicalAddress),
            ),
            (
                "libcec_configuration",
                "baseDevice",
                offset_of!(libcec_configuration, baseDevice),
            ),
            (
                "libcec_configuration",
                "tvVendor",
                offset_of!(libcec_configuration, tvVendor),
            ),
            (
                "libcec_configuration",
                "wakeDevices",
                offset_of!(libcec_configuration, wakeDevices),
            ),
            (
                "libcec_configuration",
                "powerOffDevices",
                offset_of!(libcec_configuration, powerOffDevices),
            ),
            (
                "libcec_configuration",
                "serverVersion",
                offset_of!(libcec_configuration, serverVersion),
            ),
            (
                "libcec_configuration",
                "bActivateSource",
                offset_of!(libcec_configuration, bActivateSource),
            ),
            (
                "libcec_configuration",
                "callbackParam",
                offset_of!(libcec_configuration, callbackParam),
            ),
            (
                "libcec_configuration",
                "callbacks",
                offset_of!(libcec_configuration, callbacks),
            ),
            (
                "libcec_configuration",
                "logicalAddresses",
                offset_of!(libcec_configuration, logicalAddresses),
            ),
            (
                "libcec_configuration",
                "strDeviceLanguage",
                offset_of!(libcec_configuration, strDeviceLanguage),
            ),
            (
                "libcec_configuration",
                "cecVersion",
                offset_of!(libcec_configuration, cecVersion),
            ),
            (
                "libcec_configuration",
                "comboKey",
                offset_of!(libcec_configuration, comboKey),
            ),
            (
                "libcec_configuration",
                "iDoubleTapTimeoutMs",
                offset_of!(libcec_configuration, iDoubleTapTimeoutMs),
            ),
            (
                "libcec_configuration",
                "bAutoWakeAVR",
                offset_of!(libcec_configuration, bAutoWakeAVR),
            ),
        ];
        #[cfg(libcec_ge5)]
        fields.push((
            "libcec_configuration",
            "bAutoPowerOn",
            offset_of!(libcec_configuration, bAutoPowerOn),
        ));
        #[cfg(libcec_ge7)]
        fields.push((
            "ICECCallbacks",
            "commandHandler",
            offset_of!(ICECCallbacks, commandHandler),
        ));
        #[cfg(libcec_ge8)]
        fields.extend([
            (
                "cec_adapter_descriptor",
                "strDeviceName",
                offset_of!(cec_adapter_descriptor, strDeviceName),
            ),
            (
                "libcec_configuration",
                "bAutonomousMode",
                offset_of!(libcec_configuration, bAutonomousMode),
            ),
            (
                "libcec_configuration",
                "iButtonRepeatDelayMs",
                offset_of!(libcec_configuration, iButtonRepeatDelayMs),
            ),
            (
                "libcec_configuration",
                "iDeviceVendorId",
                offset_of!(libcec_configuration, iDeviceVendorId),
            ),
        ]);

        let mut c = String::from(
            "#include <stdio.h>\n#include <stddef.h>\n#include <libcec/cecc.h>\nint main(void) {\n",
        );
        for &(ty, field, _) in &fields {
            if field.is_empty() {
                c += &format!("  printf(\"%zu\\n\", sizeof({ty}));\n");
            } else {
                c += &format!("  printf(\"%zu\\n\", offsetof({ty}, {field}));\n");
            }
        }
        c += "  return 0;\n}\n";

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("layout.c");
        let exe = dir.path().join("layout");
        std::fs::write(&src, c).unwrap();
        let include = std::path::Path::new(LIBCEC_INCLUDE_DIR).parent().unwrap();
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
        let status = std::process::Command::new(cc)
            .arg("-I")
            .arg(include)
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .status()
            .expect("a C compiler (cc) is needed to check libCEC's layouts");
        assert!(status.success());
        let out = std::process::Command::new(&exe).output().unwrap();
        let c_values: Vec<usize> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|l| l.parse().unwrap())
            .collect();
        assert_eq!(c_values.len(), fields.len());
        for (&(ty, field, rust), c) in fields.iter().zip(c_values) {
            assert_eq!(rust, c, "{ty}.{field} (empty: size)");
        }
    }

    #[test]
    fn configuration_is_cleared_like_libcec() {
        let config = libcec_configuration::cleared();
        assert_eq!(config.clientVersion, LIBCEC_VERSION_CURRENT);
        assert_eq!(config.serverVersion, LIBCEC_VERSION_CURRENT);
        // CEC_DEFAULT_SETTING_ACTIVATE_SOURCE, which ES turns off
        assert_eq!(config.bActivateSource, 1);
        assert_eq!(config.strDeviceName[0], 0);
        assert_eq!(config.deviceTypes.types, [CEC_DEVICE_TYPE_RESERVED; 5]);
        assert!(config.callbacks.is_null());
        assert!(config.callbackParam.is_null());
        // CEC_USER_CONTROL_CODE_STOP
        assert_eq!(config.comboKey as u32, user_control_code::STOP);

        let mut list = cec_device_type_list {
            types: [CEC_DEVICE_TYPE_RESERVED; 5],
        };
        list.add(CEC_DEVICE_TYPE_PLAYBACK_DEVICE);
        list.add(1);
        assert_eq!(list.types, [4, 1, 2, 2, 2]);
    }

    #[test]
    fn version_matches_installed_header() {
        let text = std::fs::read_to_string(format!("{LIBCEC_INCLUDE_DIR}/version.h")).unwrap();
        let major = LIBCEC_VERSION_CURRENT >> 16;
        assert!(text.contains(&format!("#define CEC_LIB_VERSION_MAJOR        {major}")));
        assert_eq!(cfg!(libcec_ge5), major >= 5);
        assert_eq!(cfg!(libcec_ge8), major >= 8);
    }

    /// The path every machine without a CEC adapter takes (this
    /// development machine included): libCEC initialises, finds no
    /// adapter, and the singleton keeps a null connection.
    #[test]
    fn init_without_adapter_fails_gracefully() {
        if std::path::Path::new("/dev/cec0").exists() {
            // a Linux CEC adapter: the real-hardware path, not tested here
            return;
        }
        init();
        assert!(is_initialized());
        assert!(!is_open());
        deinit();
        assert!(!is_initialized());
    }

    /// The descriptors `CECInput` hands to `libcec_detect_adapters` start
    /// all zero (`Zeroable`, in place of `std::mem::zeroed`).
    #[test]
    fn adapter_descriptor_is_zeroed() {
        use bytemuck::Zeroable;

        let d = cec_adapter_descriptor::zeroed();
        assert!(d.strComPath.iter().chain(&d.strComName).all(|&c| c == 0));
        assert_eq!(
            (
                d.iVendorId,
                d.iProductId,
                d.iFirmwareBuildDate,
                d.adapterType
            ),
            (0, 0, 0, 0)
        );
    }

    /// A `Connection` that was never opened is destroyed without being
    /// closed when dropped (ES's error paths); without an adapter, the
    /// detection finds none.
    #[test]
    fn unopened_connection_is_destroyed_on_drop() {
        use bytemuck::Zeroable;

        let mut callbacks = Box::new(ICECCallbacks::default());
        callbacks.logMessage = Some(on_log_message);
        let mut config = libcec_configuration::cleared();
        config.clientVersion = LIBCEC_VERSION_CURRENT;
        config.callbacks = &raw mut *callbacks;
        config.deviceTypes.add(CEC_DEVICE_TYPE_PLAYBACK_DEVICE);

        let connection = Connection::initialise(&mut config).expect("libcec_initialise");
        assert!(!connection.opened);
        if !std::path::Path::new("/dev/cec0").exists() {
            let mut adapters = [cec_adapter_descriptor::zeroed(); 10];
            assert!(connection.detect_adapters(&mut adapters) <= 0);
        }
        // `libcec_destroy` only: the callbacks outlive the connection
        drop(connection);
        drop(callbacks);
    }

    #[test]
    fn callbacks_other_than_key_press_only_log() {
        let null = std::ptr::null_mut::<c_void>();
        // alerts without a parameter, commands and log messages only log
        // SAFETY: valid arguments, as libCEC passes them.
        unsafe {
            on_alert(
                null,
                alert::CONNECTION_LOST as libcec_alert,
                libcec_parameter {
                    paramType: 1,
                    paramData: null,
                },
            );
        }
        let message = cec_log_message {
            message: c"hello".as_ptr(),
            level: 16,
            time: 0,
        };
        // SAFETY: as above.
        unsafe { on_log_message(null, &raw const message) };
    }
}
