//! Minimal FFI to libCEC's C API (`libcec/cecc.h`, types from
//! `libcec/cectypes.h`): what `CECInput` uses, nothing more.
//!
//! ES uses the C++ interface (`CEC::ICECAdapter` through `cecloader.h`);
//! the C functions are thin wrappers over it inside the same `libcec.so`
//! (`libcec_initialise` is `CECInitialise`, `libcec_destroy` is
//! `CECDestroy`, ...) and take the same structures.
//!
//! The structure layouts follow `cectypes.h` for the libCEC major version
//! found by `build.rs` (`cfg(libcec_ge5)`, `libcec_ge7`, `libcec_ge8`); the
//! `cec` feature's tests compile a C program against the installed header
//! and compare every size and offset used here.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]
#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_uint, c_void};

include!(concat!(env!("OUT_DIR"), "/libcec_build.rs"));

/// `libcec_connection_t`.
pub type libcec_connection_t = *mut c_void;

// C enums are `int`-sized.
pub type cec_device_type = c_int;
pub type cec_logical_address = c_int;
pub type cec_opcode = c_int;
pub type cec_user_control_code = c_int;
pub type cec_log_level = c_int;
pub type cec_version = c_int;
pub type cec_adapter_type = c_int;
pub type cec_menu_state = c_int;
pub type libcec_alert = c_int;
pub type libcec_parameter_type = c_int;

/// `CEC_DEVICE_TYPE_RESERVED`.
pub const CEC_DEVICE_TYPE_RESERVED: cec_device_type = 2;
/// `CEC_DEVICE_TYPE_PLAYBACK_DEVICE`.
pub const CEC_DEVICE_TYPE_PLAYBACK_DEVICE: cec_device_type = 4;
/// `CEC_DEFAULT_CONNECT_TIMEOUT`: `ICECAdapter::Open`'s default timeout.
pub const CEC_DEFAULT_CONNECT_TIMEOUT: u32 = 10000;
/// `CEC_MAX_DATA_PACKET_SIZE`.
pub const CEC_MAX_DATA_PACKET_SIZE: usize = 16 * 4;
/// `LIBCEC_OSD_NAME_SIZE`.
#[cfg(libcec_ge5)]
pub const LIBCEC_OSD_NAME_SIZE: usize = 15;
/// `LIBCEC_OSD_NAME_SIZE`.
#[cfg(not(libcec_ge5))]
pub const LIBCEC_OSD_NAME_SIZE: usize = 13;

/// `cec_log_message`.
#[repr(C)]
pub struct cec_log_message {
    /// the actual message, valid until returning from the log callback
    pub message: *const c_char,
    pub level: cec_log_level,
    pub time: i64,
}

/// `cec_keypress`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct cec_keypress {
    pub keycode: cec_user_control_code,
    /// the duration of the keypress
    pub duration: c_uint,
}

/// `cec_adapter_descriptor`. All-zero bytes are a valid descriptor (the
/// fields are integers and arrays of integers), so it derives `Zeroable`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable)]
pub struct cec_adapter_descriptor {
    pub strComPath: [c_char; 1024],
    pub strComName: [c_char; 1024],
    pub iVendorId: u16,
    pub iProductId: u16,
    pub iFirmwareVersion: u16,
    pub iPhysicalAddress: u16,
    pub iFirmwareBuildDate: u32,
    pub adapterType: cec_adapter_type,
    /// added in libCEC 8.0.0
    #[cfg(libcec_ge8)]
    pub strDeviceName: [c_char; 64],
}

/// `cec_datapacket`.
#[repr(C)]
pub struct cec_datapacket {
    pub data: [u8; CEC_MAX_DATA_PACKET_SIZE],
    pub size: u8,
}

/// `cec_command`.
#[repr(C)]
pub struct cec_command {
    pub initiator: cec_logical_address,
    pub destination: cec_logical_address,
    pub ack: i8,
    pub eom: i8,
    pub opcode: cec_opcode,
    pub parameters: cec_datapacket,
    pub opcode_set: i8,
    pub transmit_timeout: i32,
}

/// `cec_device_type_list`.
#[repr(C)]
pub struct cec_device_type_list {
    pub types: [cec_device_type; 5],
}

impl cec_device_type_list {
    /// `cec_device_type_list::Add` (C++ only): the type takes the first
    /// reserved slot.
    pub fn add(&mut self, r#type: cec_device_type) {
        for slot in &mut self.types {
            if *slot == CEC_DEVICE_TYPE_RESERVED {
                *slot = r#type;
                break;
            }
        }
    }
}

/// `cec_logical_addresses`.
#[repr(C)]
pub struct cec_logical_addresses {
    pub primary: cec_logical_address,
    pub addresses: [c_int; 16],
}

/// `libcec_parameter`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct libcec_parameter {
    pub paramType: libcec_parameter_type,
    pub paramData: *mut c_void,
}

/// `ICECCallbacks`.
#[repr(C)]
#[derive(Default)]
pub struct ICECCallbacks {
    pub logMessage: Option<unsafe extern "C" fn(*mut c_void, *const cec_log_message)>,
    pub keyPress: Option<unsafe extern "C" fn(*mut c_void, *const cec_keypress)>,
    pub commandReceived: Option<unsafe extern "C" fn(*mut c_void, *const cec_command)>,
    pub configurationChanged:
        Option<unsafe extern "C" fn(*mut c_void, *const libcec_configuration)>,
    pub alert: Option<unsafe extern "C" fn(*mut c_void, libcec_alert, libcec_parameter)>,
    pub menuStateChanged: Option<unsafe extern "C" fn(*mut c_void, cec_menu_state) -> c_int>,
    pub sourceActivated: Option<unsafe extern "C" fn(*mut c_void, cec_logical_address, u8)>,
    #[cfg(libcec_ge7)]
    pub commandHandler: Option<unsafe extern "C" fn(*mut c_void, *const cec_command) -> c_int>,
}

/// `libcec_configuration`.
#[repr(C)]
pub struct libcec_configuration {
    pub clientVersion: u32,
    pub strDeviceName: [c_char; LIBCEC_OSD_NAME_SIZE],
    pub deviceTypes: cec_device_type_list,
    pub bAutodetectAddress: u8,
    pub iPhysicalAddress: u16,
    pub baseDevice: cec_logical_address,
    pub iHDMIPort: u8,
    pub tvVendor: u32,
    pub wakeDevices: cec_logical_addresses,
    pub powerOffDevices: cec_logical_addresses,
    pub serverVersion: u32,
    pub bGetSettingsFromROM: u8,
    pub bActivateSource: u8,
    pub bPowerOffOnStandby: u8,
    pub callbackParam: *mut c_void,
    pub callbacks: *mut ICECCallbacks,
    pub logicalAddresses: cec_logical_addresses,
    pub iFirmwareVersion: u16,
    pub strDeviceLanguage: [c_char; 3],
    pub iFirmwareBuildDate: u32,
    pub bMonitorOnly: u8,
    pub cecVersion: cec_version,
    pub adapterType: cec_adapter_type,
    pub comboKey: cec_user_control_code,
    pub iComboKeyTimeoutMs: u32,
    pub iButtonRepeatRateMs: u32,
    pub iButtonReleaseDelayMs: u32,
    pub iDoubleTapTimeoutMs: u32,
    pub bAutoWakeAVR: u8,
    #[cfg(libcec_ge5)]
    pub bAutoPowerOn: u8,
    #[cfg(libcec_ge8)]
    pub bAutonomousMode: u8,
    #[cfg(libcec_ge8)]
    pub iButtonRepeatDelayMs: u32,
    #[cfg(libcec_ge8)]
    pub iDeviceVendorId: u32,
}

impl libcec_configuration {
    /// A configuration after `libcec_clear_configuration`, which is the
    /// C++ `libcec_configuration::Clear()` (also run by its constructor).
    pub fn cleared() -> Box<Self> {
        // SAFETY: every field is an integer, an array of integers or a
        // nullable pointer, for which all-zero bytes are valid.
        let mut config: Box<Self> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: `config` points to a valid configuration.
        unsafe { libcec_clear_configuration(&raw mut *config) };
        config
    }
}

// linked by build.rs (pkg-config `libcec`)
unsafe extern "C" {
    pub fn libcec_initialise(configuration: *mut libcec_configuration) -> libcec_connection_t;
    pub fn libcec_destroy(connection: libcec_connection_t);
    pub fn libcec_open(
        connection: libcec_connection_t,
        strPort: *const c_char,
        iTimeout: u32,
    ) -> c_int;
    pub fn libcec_close(connection: libcec_connection_t);
    pub fn libcec_clear_configuration(configuration: *mut libcec_configuration);
    pub fn libcec_detect_adapters(
        connection: libcec_connection_t,
        deviceList: *mut cec_adapter_descriptor,
        iBufSize: u8,
        strDevicePath: *const c_char,
        bQuickScan: c_int,
    ) -> i8;
}

/// The VideoCore host interface of a legacy Raspberry Pi
/// (`interface/vmcs_host/{vchost,vc_tvservice,vc_cecservice}.h` of the
/// Raspberry Pi userland), used by ES's `_RPI_` build.
#[cfg(feature = "cec-rpi")]
pub mod vc {
    use std::ffi::{c_int, c_void};

    /// `VCHI_INSTANCE_T` (an opaque handle pointer).
    pub type VCHI_INSTANCE_T = *mut c_void;
    /// `VCHI_CONNECTION_T` (opaque).
    pub type VCHI_CONNECTION_T = c_void;

    unsafe extern "C" {
        pub fn vc_host_get_vchi_state(
            initialise_instance: *mut VCHI_INSTANCE_T,
            connection: *mut *mut VCHI_CONNECTION_T,
        );
        pub fn vc_vchi_tv_init(
            initialise_instance: VCHI_INSTANCE_T,
            connections: *mut *mut VCHI_CONNECTION_T,
            num_connections: u32,
        ) -> c_int;
        pub fn vc_vchi_cec_init(
            initialise_instance: VCHI_INSTANCE_T,
            connections: *mut *mut VCHI_CONNECTION_T,
            num_connections: u32,
        );
        pub fn vc_vchi_cec_stop();
        pub fn vc_vchi_tv_stop();
    }
}
