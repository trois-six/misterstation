//! Port of `es-core/src/InputConfig.{h,cpp}`. TODO: `InputConfig` not ported yet.

pub const DEVICE_KEYBOARD: i32 = -1;
pub const DEVICE_CEC: i32 = -2;

/// `enum InputType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputType {
    Axis,
    Button,
    Hat,
    Key,
    CecButton,
    Count,
}

/// `struct Input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    pub device: i32,
    pub r#type: InputType,
    pub id: i32,
    pub value: i32,
    pub configured: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            device: DEVICE_KEYBOARD,
            r#type: InputType::Count,
            id: -1,
            value: -999,
            configured: false,
        }
    }
}

impl Input {
    pub fn new(device: i32, r#type: InputType, id: i32, value: i32, configured: bool) -> Self {
        Self {
            device,
            r#type,
            id,
            value,
            configured,
        }
    }
}

/// `class InputConfig`. Mutating methods take `&self` (interior
/// mutability) because configs are shared (`Rc<InputConfig>`) between the
/// input manager and the GUIs receiving input.
pub struct InputConfig {
    device_id: i32,
}

impl InputConfig {
    pub fn get_device_id(&self) -> i32 {
        self.device_id
    }

    pub fn is_mapped_to(&self, _name: &str, _input: Input) -> bool {
        todo!("port InputConfig::isMappedTo")
    }

    pub fn is_mapped_like(&self, _name: &str, _input: Input) -> bool {
        todo!("port InputConfig::isMappedLike")
    }
}
