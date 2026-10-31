//! Port of `es-core/src/CECInput.{h,cpp}`.
//!
//! There is no libCEC binding here, so this is the variant ES compiles when
//! `HAVE_LIBCEC` is undefined: [`init`] and [`deinit`] only create and drop
//! the (empty) singleton, and no CEC event is ever produced.
//!
//! [`get_key_code_string`] is the exception: it carries libCEC's full
//! `cec_user_control_code` table, so that `cec-button` entries of an
//! `es_input.cfg` written by a libCEC-enabled ES (RetroPie on a Raspberry
//! Pi) are named like ES names them (`Input::string()`, shown by the input
//! configuration GUI). [`get_alert_type_string`] and
//! [`get_op_code_string`] are only used by libCEC callbacks, which never
//! run here, and keep the non-libCEC variant.

use std::cell::Cell;

thread_local! {
    /// `CECInput::sInstance`: whether the singleton exists.
    static INSTANCE: Cell<bool> = const { Cell::new(false) };
}

/// `CECInput::init`.
pub fn init() {
    if !INSTANCE.get() {
        INSTANCE.set(true);
    }
} // init

/// `CECInput::deinit`.
pub fn deinit() {
    if INSTANCE.get() {
        INSTANCE.set(false);
    }
} // deinit

/// Whether [`init`] created the singleton (`sInstance != nullptr`).
pub fn is_initialized() -> bool {
    INSTANCE.get()
}

/// `CECInput::getAlertTypeString` (without libCEC).
pub fn get_alert_type_string(_type: u32) -> String {
    // without libCEC the switch only has `case 0:` falling through to
    // `default:`
    "Unknown".to_owned()
} // getAlertTypeString

/// `CECInput::getOpCodeString` (without libCEC).
pub fn get_op_code_string(_op_code: u32) -> String {
    // without libCEC the switch only has `case 0:` falling through to
    // `default:`
    "Unknown".to_owned()
} // getOpCodeString

/// libCEC's `CEC::cec_user_control_code` values (`cectypes.h`).
pub mod user_control_code {
    pub const SELECT: u32 = 0x00;
    pub const UP: u32 = 0x01;
    pub const DOWN: u32 = 0x02;
    pub const LEFT: u32 = 0x03;
    pub const RIGHT: u32 = 0x04;
    pub const RIGHT_UP: u32 = 0x05;
    pub const RIGHT_DOWN: u32 = 0x06;
    pub const LEFT_UP: u32 = 0x07;
    pub const LEFT_DOWN: u32 = 0x08;
    pub const ROOT_MENU: u32 = 0x09;
    pub const SETUP_MENU: u32 = 0x0A;
    pub const CONTENTS_MENU: u32 = 0x0B;
    pub const FAVORITE_MENU: u32 = 0x0C;
    pub const EXIT: u32 = 0x0D;
    // reserved: 0x0E - 0x0F
    pub const TOP_MENU: u32 = 0x10;
    pub const DVD_MENU: u32 = 0x11;
    // reserved: 0x12 - 0x1C
    pub const NUMBER_ENTRY_MODE: u32 = 0x1D;
    pub const NUMBER11: u32 = 0x1E;
    pub const NUMBER12: u32 = 0x1F;
    pub const NUMBER0: u32 = 0x20;
    pub const NUMBER1: u32 = 0x21;
    pub const NUMBER2: u32 = 0x22;
    pub const NUMBER3: u32 = 0x23;
    pub const NUMBER4: u32 = 0x24;
    pub const NUMBER5: u32 = 0x25;
    pub const NUMBER6: u32 = 0x26;
    pub const NUMBER7: u32 = 0x27;
    pub const NUMBER8: u32 = 0x28;
    pub const NUMBER9: u32 = 0x29;
    pub const DOT: u32 = 0x2A;
    pub const ENTER: u32 = 0x2B;
    pub const CLEAR: u32 = 0x2C;
    // reserved: 0x2D - 0x2E
    pub const NEXT_FAVORITE: u32 = 0x2F;
    pub const CHANNEL_UP: u32 = 0x30;
    pub const CHANNEL_DOWN: u32 = 0x31;
    pub const PREVIOUS_CHANNEL: u32 = 0x32;
    pub const SOUND_SELECT: u32 = 0x33;
    pub const INPUT_SELECT: u32 = 0x34;
    pub const DISPLAY_INFORMATION: u32 = 0x35;
    pub const HELP: u32 = 0x36;
    pub const PAGE_UP: u32 = 0x37;
    pub const PAGE_DOWN: u32 = 0x38;
    // reserved: 0x39 - 0x3F
    pub const POWER: u32 = 0x40;
    pub const VOLUME_UP: u32 = 0x41;
    pub const VOLUME_DOWN: u32 = 0x42;
    pub const MUTE: u32 = 0x43;
    pub const PLAY: u32 = 0x44;
    pub const STOP: u32 = 0x45;
    pub const PAUSE: u32 = 0x46;
    pub const RECORD: u32 = 0x47;
    pub const REWIND: u32 = 0x48;
    pub const FAST_FORWARD: u32 = 0x49;
    pub const EJECT: u32 = 0x4A;
    pub const FORWARD: u32 = 0x4B;
    pub const BACKWARD: u32 = 0x4C;
    pub const STOP_RECORD: u32 = 0x4D;
    pub const PAUSE_RECORD: u32 = 0x4E;
    // reserved: 0x4F
    pub const ANGLE: u32 = 0x50;
    pub const SUB_PICTURE: u32 = 0x51;
    pub const VIDEO_ON_DEMAND: u32 = 0x52;
    pub const ELECTRONIC_PROGRAM_GUIDE: u32 = 0x53;
    pub const TIMER_PROGRAMMING: u32 = 0x54;
    pub const INITIAL_CONFIGURATION: u32 = 0x55;
    pub const SELECT_BROADCAST_TYPE: u32 = 0x56;
    pub const SELECT_SOUND_PRESENTATION: u32 = 0x57;
    // reserved: 0x58 - 0x5F
    pub const PLAY_FUNCTION: u32 = 0x60;
    pub const PAUSE_PLAY_FUNCTION: u32 = 0x61;
    pub const RECORD_FUNCTION: u32 = 0x62;
    pub const PAUSE_RECORD_FUNCTION: u32 = 0x63;
    pub const STOP_FUNCTION: u32 = 0x64;
    pub const MUTE_FUNCTION: u32 = 0x65;
    pub const RESTORE_VOLUME_FUNCTION: u32 = 0x66;
    pub const TUNE_FUNCTION: u32 = 0x67;
    pub const SELECT_MEDIA_FUNCTION: u32 = 0x68;
    pub const SELECT_AV_INPUT_FUNCTION: u32 = 0x69;
    pub const SELECT_AUDIO_INPUT_FUNCTION: u32 = 0x6A;
    pub const POWER_TOGGLE_FUNCTION: u32 = 0x6B;
    pub const POWER_OFF_FUNCTION: u32 = 0x6C;
    pub const POWER_ON_FUNCTION: u32 = 0x6D;
    // reserved: 0x6E - 0x70
    pub const F1_BLUE: u32 = 0x71;
    pub const F2_RED: u32 = 0x72;
    pub const F3_GREEN: u32 = 0x73;
    pub const F4_YELLOW: u32 = 0x74;
    pub const F5: u32 = 0x75;
    pub const DATA: u32 = 0x76;
    // reserved: 0x77 - 0x90
    /// return (Samsung)
    pub const AN_RETURN: u32 = 0x91;
    /// channels list (Samsung)
    pub const AN_CHANNELS_LIST: u32 = 0x96;
    pub const MAX: u32 = 0x96;
    pub const UNKNOWN: u32 = 0xFF;
}

/// `CECInput::getKeyCodeString`, with libCEC's table (see the module
/// documentation).
pub fn get_key_code_string(key_code: u32) -> String {
    use user_control_code as c;

    match key_code {
        c::SELECT => "Select",
        c::UP => "Up",
        c::DOWN => "Down",
        c::LEFT => "Left",
        c::RIGHT => "Right",
        c::RIGHT_UP => "Right-Up",
        c::RIGHT_DOWN => "Right-Down",
        c::LEFT_UP => "Left-Up",
        c::LEFT_DOWN => "Left-Down",
        c::ROOT_MENU => "Root-Menu",
        c::SETUP_MENU => "Setup-Menu",
        c::CONTENTS_MENU => "Contents-Menu",
        c::FAVORITE_MENU => "Favorite-Menu",
        c::EXIT => "Exit",
        c::TOP_MENU => "Top-Menu",
        c::DVD_MENU => "DVD-Menu",
        c::NUMBER_ENTRY_MODE => "Number-Entry-Mode",
        c::NUMBER11 => "Number11",
        c::NUMBER12 => "Number12",
        c::NUMBER0 => "Number0",
        c::NUMBER1 => "Number1",
        c::NUMBER2 => "Number2",
        c::NUMBER3 => "Number3",
        c::NUMBER4 => "Number4",
        c::NUMBER5 => "Number5",
        c::NUMBER6 => "Number6",
        c::NUMBER7 => "Number7",
        c::NUMBER8 => "Number8",
        c::NUMBER9 => "Number9",
        c::DOT => "Dot",
        c::ENTER => "Enter",
        c::CLEAR => "Clear",
        c::NEXT_FAVORITE => "Next-Favorite",
        c::CHANNEL_UP => "Channel-Up",
        c::CHANNEL_DOWN => "Channel-Down",
        c::PREVIOUS_CHANNEL => "Previous-Channel",
        c::SOUND_SELECT => "Sound-Select",
        c::INPUT_SELECT => "Input-Select",
        c::DISPLAY_INFORMATION => "Display-Information",
        c::HELP => "Help",
        c::PAGE_UP => "Page-Up",
        c::PAGE_DOWN => "Page-Down",
        c::POWER => "Power",
        c::VOLUME_UP => "Volume-Up",
        c::VOLUME_DOWN => "Volume-Down",
        c::MUTE => "Mute",
        c::PLAY => "Play",
        c::STOP => "Stop",
        c::PAUSE => "Pause",
        c::RECORD => "Record",
        c::REWIND => "Rewind",
        c::FAST_FORWARD => "Fast-Forward",
        c::EJECT => "Eject",
        c::FORWARD => "Forward",
        c::BACKWARD => "Backward",
        c::STOP_RECORD => "Stop-Record",
        c::PAUSE_RECORD => "Pause-Record",
        c::ANGLE => "Angle",
        c::SUB_PICTURE => "Sub-Picture",
        c::VIDEO_ON_DEMAND => "Video-On-Demand",
        c::ELECTRONIC_PROGRAM_GUIDE => "Electronic-Program-Guide",
        c::TIMER_PROGRAMMING => "Timer-Programming",
        c::INITIAL_CONFIGURATION => "Initial-Configuration",
        c::SELECT_BROADCAST_TYPE => "Select-Broadcast-Type",
        c::SELECT_SOUND_PRESENTATION => "Select-Sound-Presentation",
        c::PLAY_FUNCTION => "Play-Function",
        c::PAUSE_PLAY_FUNCTION => "Pause-Play-Function",
        c::RECORD_FUNCTION => "Record-Function",
        c::PAUSE_RECORD_FUNCTION => "Pause-Record-Function",
        c::STOP_FUNCTION => "Stop-Function",
        c::MUTE_FUNCTION => "Mute-Function",
        c::RESTORE_VOLUME_FUNCTION => "Restore-Volume-Function",
        c::TUNE_FUNCTION => "Tune-Function",
        c::SELECT_MEDIA_FUNCTION => "Select-Media-Function",
        c::SELECT_AV_INPUT_FUNCTION => "Select-AV-Input-Function",
        c::SELECT_AUDIO_INPUT_FUNCTION => "Select-Audio-Input-Function",
        c::POWER_TOGGLE_FUNCTION => "Power-Toggle-Function",
        c::POWER_OFF_FUNCTION => "Power-Off-Function",
        c::POWER_ON_FUNCTION => "Power-On-Function",
        c::F1_BLUE => "F1-Blue",
        c::F2_RED => "F2-Red",
        c::F3_GREEN => "F3-Green",
        c::F4_YELLOW => "F4-Yellow",
        c::F5 => "F5",
        c::DATA => "Data",
        c::AN_RETURN => "AN-Return",
        c::AN_CHANNELS_LIST => "AN-Channels-List",
        _ => "Unknown",
    }
    .to_owned()
} // getKeyCodeString

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn key_code_strings() {
        assert_eq!(get_key_code_string(0x00), "Select");
        assert_eq!(get_key_code_string(0x01), "Up");
        assert_eq!(get_key_code_string(0x0D), "Exit");
        assert_eq!(get_key_code_string(0x0E), "Unknown");
        assert_eq!(get_key_code_string(0x20), "Number0");
        assert_eq!(get_key_code_string(0x29), "Number9");
        assert_eq!(get_key_code_string(0x2B), "Enter");
        assert_eq!(get_key_code_string(0x44), "Play");
        assert_eq!(get_key_code_string(0x71), "F1-Blue");
        assert_eq!(get_key_code_string(0x74), "F4-Yellow");
        assert_eq!(get_key_code_string(0x91), "AN-Return");
        assert_eq!(get_key_code_string(0x96), "AN-Channels-List");
        assert_eq!(get_key_code_string(0xFF), "Unknown");
        assert_eq!(get_key_code_string(u32::MAX), "Unknown");
    }

    #[test]
    fn callbacks_strings_are_unknown_without_libcec() {
        assert_eq!(get_alert_type_string(0), "Unknown");
        assert_eq!(get_alert_type_string(3), "Unknown");
        assert_eq!(get_op_code_string(0x82), "Unknown");
    }
}
