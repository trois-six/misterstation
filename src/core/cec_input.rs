//! Port of `es-core/src/CECInput.{h,cpp}`.
//!
//! With the `cec` feature this is ES's `HAVE_LIBCEC` build: [`init`]
//! opens the first CEC adapter libCEC detects, and libCEC's key press
//! callback (run on one of libCEC's threads) pushes
//! [`Event::CecButtonDown`] / [`Event::CecButtonUp`] (ES's
//! `SDL_USER_CECBUTTONDOWN` / `SDL_USER_CECBUTTONUP` user events) for
//! `InputManager::parseEvent`. With `cec-rpi`, the VideoCore TV and CEC
//! services of a legacy Raspberry Pi are restarted around libCEC like ES's
//! `_RPI_` build does.
//!
//! Without `cec` (the default, and MiSTer, which has no libCEC) this is
//! the variant ES compiles when `HAVE_LIBCEC` is undefined: [`init`] and
//! [`deinit`] only create and drop the (empty) singleton, no CEC event is
//! ever produced. ES's `getAlertTypeString` / `getOpCodeString` (and
//! libCEC's alert and opcode tables) are only compiled with `cec`, the only
//! build that calls them (ES's variant without libCEC answers `Unknown`).
//! [`get_key_code_string`] is always compiled: it always carries libCEC's full `cec_user_control_code` table, so that
//! `cec-button` entries of an `es_input.cfg` written by a libCEC-enabled
//! ES (RetroPie on a Raspberry Pi) are named like ES names them
//! (`Input::string()`, shown by the input configuration GUI).

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

#[cfg(feature = "cec")]
pub(crate) mod libcec;

use std::cell::RefCell;
#[cfg(feature = "cec")]
use std::ffi::{CStr, c_char, c_void};

#[cfg(feature = "cec")]
use super::backend::Event;
#[cfg(feature = "cec")]
use super::input_manager;

/// The members of ES's `CECInput`.
struct CecInput {
    /// `mlibCEC`: the libCEC connection, `None` (ES's null) when it could
    /// not be opened. Declared before `callbacks`, so that it is closed
    /// and destroyed before they are freed.
    #[cfg(feature = "cec")]
    connection: Option<Connection>,
    /// The callbacks `config.callbacks` points to. ES points it at a
    /// local of its constructor; libCEC keeps the pointer, so here they
    /// live as long as the connection.
    #[cfg(feature = "cec")]
    callbacks: Option<Box<libcec::ICECCallbacks>>,
}

/// A libCEC connection (`libcec_connection_t`, never null). Dropping it
/// runs `libcec_close` when [`Connection::open`] succeeded, then
/// `libcec_destroy`: the cleanup ES writes out on each of its error paths
/// and in its destructor.
#[cfg(feature = "cec")]
struct Connection {
    handle: libcec::libcec_connection_t,
    /// Whether `libcec_open` succeeded (ES only closes an opened
    /// connection: its error paths destroy without closing).
    opened: bool,
}

#[cfg(feature = "cec")]
impl Connection {
    /// `libcec_initialise`: `None` when libCEC returns null.
    ///
    /// The callbacks `config` points to must outlive the connection.
    fn initialise(config: &mut libcec::libcec_configuration) -> Option<Self> {
        // SAFETY: FFI call (no safe binding of libCEC exists); `config` is
        // a valid configuration, and the caller keeps the callbacks it
        // points to alive as long as the connection.
        let handle = unsafe { libcec::libcec_initialise(config) };
        (!handle.is_null()).then_some(Self {
            handle,
            opened: false,
        })
    }

    /// `libcec_detect_adapters` into `adapters` (no device path, quick
    /// scan): the number of adapters found, negative on error.
    fn detect_adapters(&self, adapters: &mut [libcec::cec_adapter_descriptor]) -> i8 {
        let len = u8::try_from(adapters.len()).unwrap_or(u8::MAX);
        // SAFETY: FFI call (no safe binding of libCEC exists); the
        // connection is valid and `adapters` holds at least `len`
        // descriptors.
        unsafe {
            libcec::libcec_detect_adapters(
                self.handle,
                adapters.as_mut_ptr(),
                len,
                std::ptr::null(),
                1,
            )
        }
    }

    /// `libcec_open` on the port `port`; whether it succeeded.
    fn open(&mut self, port: &CStr, timeout: u32) -> bool {
        // SAFETY: FFI call (no safe binding of libCEC exists); the
        // connection is valid and `port` is NUL-terminated.
        let opened = unsafe { libcec::libcec_open(self.handle, port.as_ptr(), timeout) } != 0;
        self.opened = opened;
        opened
    }
}

#[cfg(feature = "cec")]
impl Drop for Connection {
    fn drop(&mut self) {
        if self.opened {
            // SAFETY: FFI call (no safe binding of libCEC exists); the
            // connection is valid and open.
            unsafe { libcec::libcec_close(self.handle) };
        }
        // SAFETY: FFI call (no safe binding of libCEC exists); the
        // connection is valid, and dropping it is its last use.
        unsafe { libcec::libcec_destroy(self.handle) };
    }
}

thread_local! {
    /// `CECInput::sInstance`.
    static INSTANCE: RefCell<Option<CecInput>> = const { RefCell::new(None) };
}

/// A C string from libCEC, for the log. ES bug fixed: ES streams the
/// `char*` as is, which is undefined for a null pointer (libCEC's alerts
/// without a parameter); here it prints nothing.
///
/// # Safety
/// `s` is null or a NUL-terminated string valid for `'a`.
#[cfg(feature = "cec")]
unsafe fn c_str<'a>(s: *const c_char) -> std::borrow::Cow<'a, str> {
    if s.is_null() {
        return "".into();
    }
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(s) }.to_string_lossy()
}

/// A fixed-size `char[]` field of a libCEC structure, up to its first NUL
/// (the whole array when it has none).
#[cfg(feature = "cec")]
fn fixed_str(field: &[c_char]) -> std::borrow::Cow<'_, str> {
    let bytes: &[u8] = bytemuck::cast_slice(field);
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end])
}

#[cfg(feature = "cec")]
unsafe extern "C" fn on_alert(
    _cb_param: *mut c_void,
    r#type: libcec::libcec_alert,
    param: libcec::libcec_parameter,
) {
    log::debug!(
        "CECInput::onAlert type: {} parameter: {}",
        get_alert_type_string(r#type as u32),
        // SAFETY: libCEC passes a NUL-terminated string (or null) valid
        // during the call.
        unsafe { c_str(param.paramData.cast()) }
    );
} // onAlert

#[cfg(feature = "cec")]
unsafe extern "C" fn on_command(_cb_param: *mut c_void, command: *const libcec::cec_command) {
    // SAFETY: libCEC passes a valid command for the duration of the call.
    let opcode = unsafe { (*command).opcode };
    log::debug!(
        "CECInput::onCommand opcode: {}",
        get_op_code_string(opcode as u32)
    );
} // onCommand

/// libCEC's key press callback: a press (`duration == 0`) or release
/// becomes an `SDL_USER_CECBUTTONDOWN` / `UP` event whose `user.code` is
/// the CEC key code. Runs on a libCEC thread.
#[cfg(feature = "cec")]
pub(crate) unsafe extern "C" fn on_key_press(
    _cb_param: *mut c_void,
    key: *const libcec::cec_keypress,
) {
    // SAFETY: libCEC passes a valid key press for the duration of the call.
    let key = unsafe { *key };
    log::debug!(
        "CECInput::onKeyPress keycode: {}",
        get_key_code_string(key.keycode as u32)
    );

    let event = if key.duration > 0 {
        Event::CecButtonUp { code: key.keycode }
    } else {
        Event::CecButtonDown { code: key.keycode }
    };
    input_manager::push_event_from_any_thread(event);
} // onKeyPress

#[cfg(feature = "cec")]
unsafe extern "C" fn on_log_message(
    _cb_param: *mut c_void,
    message: *const libcec::cec_log_message,
) {
    // SAFETY: libCEC passes a valid message for the duration of the call.
    let text = unsafe { (*message).message };
    // SAFETY: libCEC passes a NUL-terminated string valid during the call.
    log::debug!("CECInput::onLogMessage message: {}", unsafe { c_str(text) });
} // onLogMessage

#[cfg(feature = "cec-rpi")]
fn vchi_tv_and_cec_init() {
    use libcec::vc;

    let mut vchi_instance: vc::VCHI_INSTANCE_T = std::ptr::null_mut();
    let mut vchi_connection: *mut vc::VCHI_CONNECTION_T = std::ptr::null_mut();
    // SAFETY: the VideoCore host interface fills both out-parameters, then
    // takes the instance and the address of one connection.
    unsafe {
        vc::vc_host_get_vchi_state(&mut vchi_instance, &mut vchi_connection);

        vc::vc_vchi_tv_init(vchi_instance, &mut vchi_connection, 1);
        vc::vc_vchi_cec_init(vchi_instance, &mut vchi_connection, 1);
    }
} // vchi_tv_and_cec_init

#[cfg(feature = "cec-rpi")]
fn vchi_tv_and_cec_deinit() {
    // SAFETY: stopping a service that is not running is a no-op.
    unsafe {
        libcec::vc::vc_vchi_cec_stop();
        libcec::vc::vc_vchi_tv_stop();
    }
} // vchi_tv_and_cec_deinit

/// `CECInput::init`.
pub fn init() {
    if !is_initialized() {
        let instance = CecInput::new();
        INSTANCE.with_borrow_mut(|i| *i = Some(instance));
    }
} // init

/// `CECInput::deinit`.
pub fn deinit() {
    // `delete sInstance` (libCEC's callbacks may log while it closes): the
    // instance is dropped at the end of this function, outside the borrow
    let _instance = INSTANCE.with_borrow_mut(Option::take);
} // deinit

/// Whether [`init`] created the singleton (`sInstance != nullptr`).
pub fn is_initialized() -> bool {
    INSTANCE.with_borrow(Option::is_some)
}

/// Whether the singleton holds an open libCEC connection (`mlibCEC`), the
/// only case where CEC events can arrive from another thread.
pub fn is_open() -> bool {
    #[cfg(feature = "cec")]
    {
        INSTANCE.with_borrow(|i| i.as_ref().is_some_and(|c| c.connection.is_some()))
    }
    #[cfg(not(feature = "cec"))]
    {
        false
    }
}

impl CecInput {
    /// `CECInput::CECInput` without libCEC.
    #[cfg(not(feature = "cec"))]
    fn new() -> Self {
        Self {}
    } // CECInput

    /// `CECInput::CECInput`.
    #[cfg(feature = "cec")]
    fn new() -> Self {
        use bytemuck::Zeroable;
        use libcec::*;

        let mut this = Self {
            connection: None,
            callbacks: None,
        };

        #[cfg(feature = "cec-rpi")]
        {
            // restart vchi tv and cec in case we just came back from another app using cec (like Kodi)
            vchi_tv_and_cec_deinit();
            vchi_tv_and_cec_init();
        }

        // callbacks.Clear(); config.Clear();
        let mut callbacks = Box::new(ICECCallbacks::default());
        let mut config = libcec_configuration::cleared();

        callbacks.alert = Some(on_alert);
        callbacks.commandReceived = Some(on_command);
        callbacks.keyPress = Some(on_key_press);
        callbacks.logMessage = Some(on_log_message);

        // sprintf(config.strDeviceName, "RetroPie ES");
        // the OSD name the TV shows: MiSTerStation's (13 characters, within
        // CEC's 14) in place of ES's
        for (dst, &src) in config.strDeviceName.iter_mut().zip(b"MiSTerStation\0") {
            *dst = src as c_char;
        }
        config.clientVersion = LIBCEC_VERSION_CURRENT;
        config.bActivateSource = 0;
        config.callbacks = &raw mut *callbacks;
        config.deviceTypes.add(CEC_DEVICE_TYPE_PLAYBACK_DEVICE);

        let connection = Connection::initialise(&mut config);
        this.callbacks = Some(callbacks);

        let Some(mut connection) = connection else {
            log::error!("CECInput::LibCecInitialise failed");
            return this;
        };

        let mut adapters = [cec_adapter_descriptor::zeroed(); 10];
        let num_adapters = connection.detect_adapters(&mut adapters);

        if num_adapters <= 0 {
            log::error!("CECInput::mAdapter->DetectAdapters failed");
            // `connection` is destroyed here
            return this;
        }

        for (i, adapter) in adapters.iter().take(num_adapters as usize).enumerate() {
            log::debug!(
                "CEC adapter: {i} path: {} name: {}",
                fixed_str(&adapter.strComPath),
                fixed_str(&adapter.strComName)
            );
        }

        // libCEC writes C strings into the zeroed descriptor; a name that
        // filled the whole array would be read past it: cut it
        if let Some(last) = adapters[0].strComName.last_mut() {
            *last = 0;
        }
        let port: &[u8] = bytemuck::cast_slice(&adapters[0].strComName);
        let port = CStr::from_bytes_until_nul(port).unwrap_or_default();
        if !connection.open(port, CEC_DEFAULT_CONNECT_TIMEOUT) {
            log::error!("CECInput::mAdapter->Open failed");
            // `connection` is destroyed here
            return this;
        }

        this.connection = Some(connection);
        this
    } // CECInput
}

/// `CECInput::~CECInput`.
#[cfg(feature = "cec")]
impl Drop for CecInput {
    fn drop(&mut self) {
        // closes and destroys the connection (before the VideoCore services
        // stop, and before the callbacks it points to are freed)
        self.connection = None;

        #[cfg(feature = "cec-rpi")]
        {
            // deinit vchi tv and cec in case we are going to launch another app using cec (like Kodi)
            vchi_tv_and_cec_deinit();
        }
    } // ~CECInput
}

/// libCEC's `CEC::libcec_alert` values (`cectypes.h`).
#[cfg(feature = "cec")]
pub mod alert {
    pub const SERVICE_DEVICE: u32 = 0;
    pub const CONNECTION_LOST: u32 = 1;
    pub const PERMISSION_ERROR: u32 = 2;
    pub const PORT_BUSY: u32 = 3;
    pub const PHYSICAL_ADDRESS_ERROR: u32 = 4;
    pub const TV_POLL_FAILED: u32 = 5;
}

/// `CECInput::getAlertTypeString`.
#[cfg(feature = "cec")]
pub fn get_alert_type_string(r#type: u32) -> String {
    use alert as c;

    match r#type {
        c::SERVICE_DEVICE => "Service-Device",
        c::CONNECTION_LOST => "Connection-Lost",
        c::PERMISSION_ERROR => "Permission-Error",
        c::PORT_BUSY => "Port-Busy",
        c::PHYSICAL_ADDRESS_ERROR => "Physical-Address-Error",
        c::TV_POLL_FAILED => "TV-Poll-Failed",
        _ => "Unknown",
    }
    .to_owned()
} // getAlertTypeString

/// libCEC's `CEC::cec_opcode` values (`cectypes.h`).
#[cfg(feature = "cec")]
pub mod opcode {
    pub const ACTIVE_SOURCE: u32 = 0x82;
    pub const IMAGE_VIEW_ON: u32 = 0x04;
    pub const TEXT_VIEW_ON: u32 = 0x0D;
    pub const INACTIVE_SOURCE: u32 = 0x9D;
    pub const REQUEST_ACTIVE_SOURCE: u32 = 0x85;
    pub const ROUTING_CHANGE: u32 = 0x80;
    pub const ROUTING_INFORMATION: u32 = 0x81;
    pub const SET_STREAM_PATH: u32 = 0x86;
    pub const STANDBY: u32 = 0x36;
    pub const RECORD_OFF: u32 = 0x0B;
    pub const RECORD_ON: u32 = 0x09;
    pub const RECORD_STATUS: u32 = 0x0A;
    pub const RECORD_TV_SCREEN: u32 = 0x0F;
    pub const CLEAR_ANALOGUE_TIMER: u32 = 0x33;
    pub const CLEAR_DIGITAL_TIMER: u32 = 0x99;
    pub const CLEAR_EXTERNAL_TIMER: u32 = 0xA1;
    pub const SET_ANALOGUE_TIMER: u32 = 0x34;
    pub const SET_DIGITAL_TIMER: u32 = 0x97;
    pub const SET_EXTERNAL_TIMER: u32 = 0xA2;
    pub const SET_TIMER_PROGRAM_TITLE: u32 = 0x67;
    pub const TIMER_CLEARED_STATUS: u32 = 0x43;
    pub const TIMER_STATUS: u32 = 0x35;
    pub const CEC_VERSION: u32 = 0x9E;
    pub const GET_CEC_VERSION: u32 = 0x9F;
    pub const GIVE_PHYSICAL_ADDRESS: u32 = 0x83;
    pub const GET_MENU_LANGUAGE: u32 = 0x91;
    pub const REPORT_PHYSICAL_ADDRESS: u32 = 0x84;
    pub const SET_MENU_LANGUAGE: u32 = 0x32;
    pub const DECK_CONTROL: u32 = 0x42;
    pub const DECK_STATUS: u32 = 0x1B;
    pub const GIVE_DECK_STATUS: u32 = 0x1A;
    pub const PLAY: u32 = 0x41;
    pub const GIVE_TUNER_DEVICE_STATUS: u32 = 0x08;
    pub const SELECT_ANALOGUE_SERVICE: u32 = 0x92;
    pub const SELECT_DIGITAL_SERVICE: u32 = 0x93;
    pub const TUNER_DEVICE_STATUS: u32 = 0x07;
    pub const TUNER_STEP_DECREMENT: u32 = 0x06;
    pub const TUNER_STEP_INCREMENT: u32 = 0x05;
    pub const DEVICE_VENDOR_ID: u32 = 0x87;
    pub const GIVE_DEVICE_VENDOR_ID: u32 = 0x8C;
    pub const VENDOR_COMMAND: u32 = 0x89;
    pub const VENDOR_COMMAND_WITH_ID: u32 = 0xA0;
    pub const VENDOR_REMOTE_BUTTON_DOWN: u32 = 0x8A;
    pub const VENDOR_REMOTE_BUTTON_UP: u32 = 0x8B;
    pub const SET_OSD_STRING: u32 = 0x64;
    pub const GIVE_OSD_NAME: u32 = 0x46;
    pub const SET_OSD_NAME: u32 = 0x47;
    pub const MENU_REQUEST: u32 = 0x8D;
    pub const MENU_STATUS: u32 = 0x8E;
    pub const USER_CONTROL_PRESSED: u32 = 0x44;
    pub const USER_CONTROL_RELEASE: u32 = 0x45;
    pub const GIVE_DEVICE_POWER_STATUS: u32 = 0x8F;
    pub const REPORT_POWER_STATUS: u32 = 0x90;
    pub const FEATURE_ABORT: u32 = 0x00;
    pub const ABORT: u32 = 0xFF;
    pub const GIVE_AUDIO_STATUS: u32 = 0x71;
    pub const GIVE_SYSTEM_AUDIO_MODE_STATUS: u32 = 0x7D;
    pub const REPORT_AUDIO_STATUS: u32 = 0x7A;
    pub const SET_SYSTEM_AUDIO_MODE: u32 = 0x72;
    pub const SYSTEM_AUDIO_MODE_REQUEST: u32 = 0x70;
    pub const SYSTEM_AUDIO_MODE_STATUS: u32 = 0x7E;
    pub const SET_AUDIO_RATE: u32 = 0x9A;
    // CEC 1.4
    pub const REPORT_SHORT_AUDIO_DESCRIPTORS: u32 = 0xA3;
    pub const REQUEST_SHORT_AUDIO_DESCRIPTORS: u32 = 0xA4;
    pub const START_ARC: u32 = 0xC0;
    pub const REPORT_ARC_STARTED: u32 = 0xC1;
    pub const REPORT_ARC_ENDED: u32 = 0xC2;
    pub const REQUEST_ARC_START: u32 = 0xC3;
    pub const REQUEST_ARC_END: u32 = 0xC4;
    pub const END_ARC: u32 = 0xC5;
    pub const CDC: u32 = 0xF8;
    // when this opcode is set, no opcode will be sent to the device. this is one of the reserved numbers
    pub const NONE: u32 = 0xFD;
}

/// `CECInput::getOpCodeString`.
#[cfg(feature = "cec")]
pub fn get_op_code_string(op_code: u32) -> String {
    use opcode as c;

    match op_code {
        c::ACTIVE_SOURCE => "Active-Source",
        c::IMAGE_VIEW_ON => "Image-View-On",
        c::TEXT_VIEW_ON => "Text-View-On",
        c::INACTIVE_SOURCE => "Inactive-Source",
        c::REQUEST_ACTIVE_SOURCE => "Request-Active-Source",
        c::ROUTING_CHANGE => "Routing-Change",
        c::ROUTING_INFORMATION => "Routing-Information",
        c::SET_STREAM_PATH => "Set-Stream-Path",
        c::STANDBY => "Standby",
        c::RECORD_OFF => "Record-Off",
        c::RECORD_ON => "Record-On",
        c::RECORD_STATUS => "Record-Status",
        c::RECORD_TV_SCREEN => "Record-TV-Screen",
        c::CLEAR_ANALOGUE_TIMER => "Clear-Analogue-Timer",
        c::CLEAR_DIGITAL_TIMER => "Clear-Digital-Timer",
        c::CLEAR_EXTERNAL_TIMER => "Clear-External-Timer",
        c::SET_ANALOGUE_TIMER => "Set-Analogue-Timer",
        c::SET_DIGITAL_TIMER => "Set-Digital-Timer",
        c::SET_EXTERNAL_TIMER => "Set-External-Timer",
        c::SET_TIMER_PROGRAM_TITLE => "Set-Timer-Program-Title",
        c::TIMER_CLEARED_STATUS => "Timer-Cleared-Status",
        c::TIMER_STATUS => "Timer-Status",
        c::CEC_VERSION => "CEC-Version",
        c::GET_CEC_VERSION => "Get-CEC-Version",
        c::GIVE_PHYSICAL_ADDRESS => "Give-Physical-Address",
        c::GET_MENU_LANGUAGE => "Get-Menu-Language",
        c::REPORT_PHYSICAL_ADDRESS => "Report-Physical-Address",
        c::SET_MENU_LANGUAGE => "Set-Menu-Language",
        c::DECK_CONTROL => "Deck-Control",
        c::DECK_STATUS => "Deck-Status",
        c::GIVE_DECK_STATUS => "Give-Deck-Status",
        c::PLAY => "Play",
        c::GIVE_TUNER_DEVICE_STATUS => "Give-Tuner-Device-Status",
        c::SELECT_ANALOGUE_SERVICE => "Select-Analogue-Service",
        c::SELECT_DIGITAL_SERVICE => "Select-Digital-Service",
        c::TUNER_DEVICE_STATUS => "Tuner-Device-Status",
        c::TUNER_STEP_DECREMENT => "Tuner-Step-Decrement",
        c::TUNER_STEP_INCREMENT => "Tuner-Step-Increment",
        c::DEVICE_VENDOR_ID => "Device-Vendor-ID",
        c::GIVE_DEVICE_VENDOR_ID => "Give-Device-Vendor-ID",
        c::VENDOR_COMMAND => "Vendor-Command",
        c::VENDOR_COMMAND_WITH_ID => "Vendor-Command-With-ID",
        c::VENDOR_REMOTE_BUTTON_DOWN => "Vendor-Remote-Button-Down",
        c::VENDOR_REMOTE_BUTTON_UP => "Vendor-Remote-Button-Up",
        c::SET_OSD_STRING => "Set-OSD-String",
        c::GIVE_OSD_NAME => "Give-OSD-Name",
        c::SET_OSD_NAME => "Set-OSD-Name",
        c::MENU_REQUEST => "Menu-Request",
        c::MENU_STATUS => "Menu-Status",
        c::USER_CONTROL_PRESSED => "User-Control-Pressed",
        c::USER_CONTROL_RELEASE => "User-Control-Release",
        c::GIVE_DEVICE_POWER_STATUS => "Give-Device-Power-Status",
        c::REPORT_POWER_STATUS => "Report-Power-Status",
        c::FEATURE_ABORT => "Feature-Abort",
        c::ABORT => "Abort",
        c::GIVE_AUDIO_STATUS => "Give-Audio-Status",
        c::GIVE_SYSTEM_AUDIO_MODE_STATUS => "Give-System-Audio-Mode-Status",
        c::REPORT_AUDIO_STATUS => "Report-Audio-Status",
        c::SET_SYSTEM_AUDIO_MODE => "Set-System-Audio-Mode",
        c::SYSTEM_AUDIO_MODE_REQUEST => "System-Audio-Mode-Request",
        c::SYSTEM_AUDIO_MODE_STATUS => "System-Audio-Mode-Status",
        c::SET_AUDIO_RATE => "Set-Audio-Rate",
        c::START_ARC => "Start-Arc",
        c::REPORT_ARC_STARTED => "Report-Arc-Started",
        c::REPORT_ARC_ENDED => "Report-Arc-Ended",
        c::REQUEST_ARC_START => "Request-Arc-Start",
        c::REQUEST_ARC_END => "Request-Arc-End",
        c::END_ARC => "End-Arc",
        c::CDC => "CDC",
        c::NONE => "None",
        _ => "Unknown",
    }
    .to_owned()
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

/// `CECInput::getKeyCodeString`, with libCEC's table even without the
/// `cec` feature (see the module documentation).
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
mod tests;
