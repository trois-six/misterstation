//! Vulkan instance and device: creation, physical device and queue family
//! selection, memory type lookup. Each wrapper destroys its Vulkan object
//! when dropped; owners declare them in reverse creation order.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};

use ash::vk;
use log::{debug, error, info, warn};

/// The Khronos validation layer, enabled in debug builds when installed
/// (Debian package `vulkan-validationlayers`).
const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// Error-severity validation messages seen by this process (tests assert
/// that rendering produced none).
pub(super) static VALIDATION_ERRORS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _types: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the loader passes a valid callback data structure whose
    // message, when present, is a NUL-terminated string.
    let message = unsafe {
        if data.is_null() || (*data).p_message.is_null() {
            std::borrow::Cow::Borrowed("")
        } else {
            CStr::from_ptr((*data).p_message).to_string_lossy()
        }
    };
    // Tests have no logger: show what made them fail.
    #[cfg(test)]
    eprintln!("Vulkan validation ({severity:?}): {message}");
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
        error!("Vulkan validation: {message}");
    } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        warn!("Vulkan validation: {message}");
    } else {
        debug!("Vulkan validation: {message}");
    }
    vk::FALSE
}

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// Preference among device types: a discrete GPU first, the CPU
/// implementation (lavapipe) last.
pub fn device_type_rank(kind: vk::PhysicalDeviceType) -> u32 {
    match kind {
        vk::PhysicalDeviceType::DISCRETE_GPU => 4,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 3,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::CPU => 0,
        _ => 1,
    }
}

/// Graphics and present queue families, given each family's flags and
/// whether it can present (always `true` without a surface): a family
/// doing both is preferred, so no ownership transfer is needed.
pub fn pick_queue_families(families: &[(vk::QueueFlags, bool)]) -> Option<(u32, u32)> {
    let graphics = |f: &(vk::QueueFlags, bool)| f.0.contains(vk::QueueFlags::GRAPHICS);
    if let Some(i) = families.iter().position(|f| graphics(f) && f.1) {
        return Some((i as u32, i as u32));
    }
    let g = families.iter().position(graphics)?;
    let p = families.iter().position(|f| f.1)?;
    Some((g as u32, p as u32))
}

/// `vkGetPhysicalDeviceMemoryProperties` lookup: the first memory type
/// allowed by `type_bits` that has all of `flags`.
pub fn find_memory_type(
    props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    flags: vk::MemoryPropertyFlags,
) -> Option<u32> {
    (0..props.memory_type_count).find(|&i| {
        type_bits & (1 << i) != 0
            && props.memory_types[i as usize]
                .property_flags
                .contains(flags)
    })
}

// ---------------------------------------------------------------------------
// Instance

/// `VkInstance`, with the debug messenger when validation is on.
pub(super) struct InstanceBox {
    pub entry: ash::Entry,
    pub instance: ash::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    /// The validation layer is enabled and reports through `debug`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub validation: bool,
}

impl InstanceBox {
    /// Creates a Vulkan 1.0 instance with `extensions` (the window system's
    /// surface extensions, from SDL), plus the validation layer and
    /// `VK_EXT_debug_utils` when `validation` is asked and they are
    /// installed.
    pub fn new(entry: ash::Entry, extensions: &[&str], validation: bool) -> Result<Self, String> {
        let mut names: Vec<CString> = extensions
            .iter()
            .map(|e| CString::new(*e).map_err(|_| format!("bad extension name {e:?}")))
            .collect::<Result<_, _>>()?;

        let mut layers: Vec<*const c_char> = Vec::new();
        let mut debug = false;
        let mut has_layer = false;
        if validation {
            // SAFETY: plain loader queries.
            let (available_layers, available_exts) = unsafe {
                (
                    entry
                        .enumerate_instance_layer_properties()
                        .unwrap_or_default(),
                    entry
                        .enumerate_instance_extension_properties(None)
                        .unwrap_or_default(),
                )
            };
            has_layer = available_layers
                .iter()
                .any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER));
            let has_debug = available_exts
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(ash::ext::debug_utils::NAME));
            if has_layer {
                layers.push(VALIDATION_LAYER.as_ptr());
            } else {
                info!("Vulkan validation layer not installed");
            }
            if has_debug {
                names.push(ash::ext::debug_utils::NAME.to_owned());
                debug = true;
            }
        }
        let ext_ptrs: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();

        let app = vk::ApplicationInfo::default()
            .application_name(c"MiSTerStation")
            .application_version(1)
            .engine_name(c"MiSTerStation")
            .api_version(vk::API_VERSION_1_0);
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_layer_names(&layers)
            .enabled_extension_names(&ext_ptrs);
        // SAFETY: `info` and everything it points to outlive the call.
        let instance = unsafe { entry.create_instance(&info, None) }
            .map_err(|e| format!("vkCreateInstance failed: {e}"))?;

        let debug = if debug {
            let loader = ash::ext::debug_utils::Instance::new(&entry, &instance);
            let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(
                    vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                        | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
                )
                .message_type(
                    vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                        | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                        | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                )
                .pfn_user_callback(Some(debug_callback));
            // SAFETY: the instance was created with VK_EXT_debug_utils.
            match unsafe { loader.create_debug_utils_messenger(&info, None) } {
                Ok(m) => Some((loader, m)),
                Err(e) => {
                    warn!("vkCreateDebugUtilsMessengerEXT failed: {e}");
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            entry,
            instance,
            validation: has_layer && debug.is_some(),
            debug,
        })
    }
}

impl Drop for InstanceBox {
    fn drop(&mut self) {
        // SAFETY: every object created from the instance was destroyed by
        // its owner, declared (and so dropped) before this.
        unsafe {
            if let Some((loader, messenger)) = self.debug.take() {
                loader.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

// ---------------------------------------------------------------------------
// Device

/// The surface a device must be able to present to.
pub(super) struct SurfaceQuery<'a> {
    pub loader: &'a ash::khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
}

/// `VkDevice` with its queues and the physical device facts the backend
/// needs.
pub(super) struct DeviceBox {
    pub device: ash::Device,
    pub physical: vk::PhysicalDevice,
    pub graphics_family: u32,
    pub present_family: u32,
    pub graphics_queue: vk::Queue,
    pub present_queue: vk::Queue,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub max_image_dimension: u32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: String,
    /// `VK_FORMAT_B8G8R8A8_UNORM` can be sampled (mandatory in Vulkan 1.0,
    /// checked anyway).
    pub bgra_sampled: bool,
}

/// One usable physical device.
struct Candidate {
    physical: vk::PhysicalDevice,
    props: vk::PhysicalDeviceProperties,
    families: (u32, u32),
}

/// The physical devices able to render (and present to `surface`, if
/// given), in enumeration order.
fn candidates(instance: &ash::Instance, surface: Option<&SurfaceQuery<'_>>) -> Vec<Candidate> {
    // SAFETY: plain queries on a live instance.
    let physicals = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
    let mut out = Vec::new();
    for physical in physicals {
        // SAFETY: `physical` comes from this instance.
        let (props, queues, exts) = unsafe {
            (
                instance.get_physical_device_properties(physical),
                instance.get_physical_device_queue_family_properties(physical),
                instance
                    .enumerate_device_extension_properties(physical)
                    .unwrap_or_default(),
            )
        };
        if surface.is_some()
            && !exts
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(ash::khr::swapchain::NAME))
        {
            continue;
        }
        let families: Vec<(vk::QueueFlags, bool)> = queues
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let present = surface.is_none_or(|s| {
                    // SAFETY: the surface and the device belong to this
                    // instance.
                    unsafe {
                        s.loader
                            .get_physical_device_surface_support(physical, i as u32, s.surface)
                    }
                    .unwrap_or(false)
                });
                (q.queue_flags, present && q.queue_count > 0)
            })
            .collect();
        if let Some(families) = pick_queue_families(&families) {
            out.push(Candidate {
                physical,
                props,
                families,
            });
        }
    }
    out
}

/// Number of physical devices able to render offscreen (tests).
#[cfg(test)]
pub(super) fn device_count(instance: &ash::Instance) -> usize {
    candidates(instance, None).len()
}

impl DeviceBox {
    /// Picks a physical device (the best ranked one, or the `only`-th
    /// usable one) and creates the logical device with its graphics and
    /// present queues, plus `VK_KHR_swapchain` when presenting to
    /// `surface`.
    pub fn new(
        instance: &ash::Instance,
        surface: Option<&SurfaceQuery<'_>>,
        only: Option<usize>,
    ) -> Result<Self, String> {
        let mut list = candidates(instance, surface);
        let pick = match only {
            Some(i) if i < list.len() => i,
            Some(i) => return Err(format!("no Vulkan device #{i}")),
            // Highest rank, first enumerated on ties (Mesa's device-select
            // layer puts the user's choice first).
            None => list
                .iter()
                .enumerate()
                .rev()
                .max_by_key(|(_, c)| {
                    (
                        c.families.0 == c.families.1,
                        device_type_rank(c.props.device_type),
                    )
                })
                .map(|(i, _)| i)
                .ok_or("no Vulkan device able to render to the window")?,
        };
        let c = list.swap_remove(pick);
        let name = c
            .props
            .device_name_as_c_str()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let v = c.props.api_version;
        info!("Vulkan device: {name} ({:?})", c.props.device_type);
        info!(
            "Vulkan version: {}.{}.{}, driver {:#x}",
            vk::api_version_major(v),
            vk::api_version_minor(v),
            vk::api_version_patch(v),
            c.props.driver_version
        );

        let (graphics_family, present_family) = c.families;
        let priorities = [1.0f32];
        let mut queue_infos = vec![
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(graphics_family)
                .queue_priorities(&priorities),
        ];
        if present_family != graphics_family {
            queue_infos.push(
                vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(present_family)
                    .queue_priorities(&priorities),
            );
        }
        let exts = [ash::khr::swapchain::NAME.as_ptr()];
        let exts: &[*const c_char] = if surface.is_some() { &exts } else { &[] };
        let features = vk::PhysicalDeviceFeatures::default();
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_infos)
            .enabled_extension_names(exts)
            .enabled_features(&features);
        // SAFETY: `info` and what it points to outlive the call; the
        // physical device belongs to `instance`.
        let device = unsafe { instance.create_device(c.physical, &info, None) }
            .map_err(|e| format!("vkCreateDevice failed: {e}"))?;
        // SAFETY: both families were requested with one queue each.
        let (graphics_queue, present_queue, memory, bgra) = unsafe {
            (
                device.get_device_queue(graphics_family, 0),
                device.get_device_queue(present_family, 0),
                instance.get_physical_device_memory_properties(c.physical),
                instance
                    .get_physical_device_format_properties(c.physical, vk::Format::B8G8R8A8_UNORM),
            )
        };
        Ok(Self {
            device,
            physical: c.physical,
            graphics_family,
            present_family,
            graphics_queue,
            present_queue,
            memory,
            max_image_dimension: c.props.limits.max_image_dimension2_d,
            name,
            bgra_sampled: bgra
                .optimal_tiling_features
                .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE),
        })
    }
}

impl Drop for DeviceBox {
    fn drop(&mut self) {
        // SAFETY: the owners of every object created from the device are
        // dropped before it; waiting makes sure the GPU is done with them.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_gpus_rank_first_and_cpus_last() {
        let r = device_type_rank;
        assert!(
            r(vk::PhysicalDeviceType::DISCRETE_GPU) > r(vk::PhysicalDeviceType::INTEGRATED_GPU)
        );
        assert!(r(vk::PhysicalDeviceType::INTEGRATED_GPU) > r(vk::PhysicalDeviceType::VIRTUAL_GPU));
        assert!(r(vk::PhysicalDeviceType::OTHER) > r(vk::PhysicalDeviceType::CPU));
    }

    #[test]
    fn queue_family_doing_both_is_preferred() {
        let g = vk::QueueFlags::GRAPHICS | vk::QueueFlags::TRANSFER;
        let c = vk::QueueFlags::COMPUTE;
        assert_eq!(
            pick_queue_families(&[(g, false), (c, true), (g, true)]),
            Some((2, 2))
        );
        assert_eq!(pick_queue_families(&[(g, false), (c, true)]), Some((0, 1)));
        assert_eq!(pick_queue_families(&[(c, true)]), None);
        assert_eq!(pick_queue_families(&[(g, false)]), None);
        assert_eq!(pick_queue_families(&[]), None);
    }

    #[test]
    fn memory_type_needs_allowed_bit_and_all_flags() {
        let mut props = vk::PhysicalDeviceMemoryProperties {
            memory_type_count: 3,
            ..Default::default()
        };
        props.memory_types[0].property_flags = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        props.memory_types[1].property_flags =
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        props.memory_types[2].property_flags = vk::MemoryPropertyFlags::DEVICE_LOCAL
            | vk::MemoryPropertyFlags::HOST_VISIBLE
            | vk::MemoryPropertyFlags::HOST_COHERENT;
        let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        assert_eq!(find_memory_type(&props, 0b111, host), Some(1));
        assert_eq!(find_memory_type(&props, 0b101, host), Some(2));
        assert_eq!(
            find_memory_type(&props, 0b110, vk::MemoryPropertyFlags::DEVICE_LOCAL),
            Some(2)
        );
        assert_eq!(find_memory_type(&props, 0b001, host), None);
        // Bits beyond memory_type_count are ignored.
        assert_eq!(
            find_memory_type(&props, 0b1000, vk::MemoryPropertyFlags::empty()),
            None
        );
    }
}
