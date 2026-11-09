//! Window surface and swapchain: format, present mode, extent and image
//! count selection, framebuffers, recreation.

#![allow(unsafe_code)]

use ash::vk;
use log::warn;

use super::context::DeviceBox;

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// Swapchain formats that store the shaders' values as they are (UNORM,
/// no sRGB encoding, like a GL default framebuffer), in order of
/// preference: 8-bit first (the GL backends' visual), then the deeper or
/// shallower ones a display may offer instead (a GL context on such a
/// visual quantizes the same way).
const UNORM_FORMATS: [vk::Format; 8] = [
    vk::Format::B8G8R8A8_UNORM,
    vk::Format::R8G8B8A8_UNORM,
    vk::Format::A8B8G8R8_UNORM_PACK32,
    vk::Format::A2B10G10R10_UNORM_PACK32,
    vk::Format::A2R10G10B10_UNORM_PACK32,
    vk::Format::R16G16B16A16_UNORM,
    vk::Format::R5G6B5_UNORM_PACK16,
    vk::Format::B5G6R5_UNORM_PACK16,
];

/// Whether writes to `format` are sRGB-encoded (and blending decodes
/// first): colors would come out lighter than on GL.
pub fn is_srgb_encoded(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::R8_SRGB
            | vk::Format::R8G8_SRGB
            | vk::Format::R8G8B8_SRGB
            | vk::Format::B8G8R8_SRGB
            | vk::Format::R8G8B8A8_SRGB
            | vk::Format::B8G8R8A8_SRGB
            | vk::Format::A8B8G8R8_SRGB_PACK32
    )
}

/// The swapchain format and color space: UNORM in the sRGB (non-linear)
/// color space, so the values the shaders write reach the display as they
/// are, like on a GL default framebuffer, and blending and output match
/// the other backends. Without one, a format that is not sRGB-encoded in
/// that color space, then the first offered (with a warning: colors may
/// differ).
pub fn choose_surface_format(formats: &[vk::SurfaceFormatKHR]) -> Option<vk::SurfaceFormatKHR> {
    let srgb = vk::ColorSpaceKHR::SRGB_NONLINEAR;
    // A single UNDEFINED entry means "anything goes".
    if formats.len() == 1 && formats[0].format == vk::Format::UNDEFINED {
        return Some(vk::SurfaceFormatKHR {
            format: vk::Format::B8G8R8A8_UNORM,
            color_space: srgb,
        });
    }
    for want in UNORM_FORMATS {
        if let Some(f) = formats
            .iter()
            .find(|f| f.format == want && f.color_space == srgb)
        {
            return Some(*f);
        }
    }
    let other = formats
        .iter()
        .find(|f| f.color_space == srgb && !is_srgb_encoded(f.format))
        .or(formats.first())
        .copied();
    if let Some(f) = other {
        warn!(
            "Vulkan: no UNORM sRGB swapchain format, using {:?} ({:?}): colors may differ",
            f.format, f.color_space
        );
    }
    other
}

/// The format to switch to when the surface's formats changed (checked
/// when the swapchain is recreated): `None` while `current` is still the
/// choice.
pub fn changed_surface_format(
    current: vk::SurfaceFormatKHR,
    formats: &[vk::SurfaceFormatKHR],
) -> Option<vk::SurfaceFormatKHR> {
    choose_surface_format(formats).filter(|f| *f != current)
}

/// `setSwapInterval`: FIFO (vertical retrace) when `vsync`, otherwise the
/// first available of MAILBOX and IMMEDIATE (no wait), FIFO as the always
/// available fallback.
pub fn choose_present_mode(vsync: bool, available: &[vk::PresentModeKHR]) -> vk::PresentModeKHR {
    if !vsync {
        for mode in [vk::PresentModeKHR::MAILBOX, vk::PresentModeKHR::IMMEDIATE] {
            if available.contains(&mode) {
                return mode;
            }
        }
    }
    vk::PresentModeKHR::FIFO
}

/// The swapchain size: the surface's when it imposes one, otherwise the
/// window's drawable size within the allowed range.
pub fn choose_extent(caps: &vk::SurfaceCapabilitiesKHR, drawable: (u32, u32)) -> vk::Extent2D {
    if caps.current_extent.width != u32::MAX {
        return caps.current_extent;
    }
    vk::Extent2D {
        width: drawable
            .0
            .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
        height: drawable
            .1
            .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
    }
}

/// One image more than the minimum, so acquiring rarely blocks.
pub fn choose_image_count(caps: &vk::SurfaceCapabilitiesKHR) -> u32 {
    let n = caps.min_image_count + 1;
    if caps.max_image_count > 0 {
        n.min(caps.max_image_count)
    } else {
        n
    }
}

/// Opaque when possible: the window shows the frame as is.
pub fn choose_composite_alpha(supported: vk::CompositeAlphaFlagsKHR) -> vk::CompositeAlphaFlagsKHR {
    for flag in [
        vk::CompositeAlphaFlagsKHR::OPAQUE,
        vk::CompositeAlphaFlagsKHR::INHERIT,
        vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
    ] {
        if supported.contains(flag) {
            return flag;
        }
    }
    vk::CompositeAlphaFlagsKHR::OPAQUE
}

// ---------------------------------------------------------------------------
// Surface

/// `VkSurfaceKHR` created by SDL for the window.
pub(super) struct SurfaceBox {
    pub loader: ash::khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
}

impl Drop for SurfaceBox {
    fn drop(&mut self) {
        // SAFETY: the swapchain using the surface is dropped before it.
        unsafe { self.loader.destroy_surface(self.surface, None) };
    }
}

// ---------------------------------------------------------------------------
// Swapchain

pub(super) struct Swapchain {
    device: ash::Device,
    loader: ash::khr::swapchain::Device,
    pub handle: vk::SwapchainKHR,
    pub extent: vk::Extent2D,
    /// The extent came from the window size (the surface has none), so a
    /// window resize needs a check by the caller.
    pub extent_from_window: bool,
    /// The images, their views and framebuffers.
    pub images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    pub framebuffers: Vec<vk::Framebuffer>,
    /// The images can be copied from (`TRANSFER_SRC` usage, asked for by
    /// the screen effects).
    pub copyable: bool,
    /// Signaled when an image's rendering is done; waited for by its
    /// presentation. One per image: a presentation may still wait on it
    /// when the frame slot comes around again.
    pub render_finished: Vec<vk::Semaphore>,
}

/// What a swapchain is created from.
pub(super) struct SwapchainParams<'a> {
    pub instance: &'a ash::Instance,
    pub device: &'a DeviceBox,
    pub surface: &'a SurfaceBox,
    pub format: vk::SurfaceFormatKHR,
    pub present_mode: vk::PresentModeKHR,
    pub render_pass: vk::RenderPass,
    pub drawable: (u32, u32),
    /// The images must be copyable (screen effects), when the surface
    /// allows it.
    pub transfer_src: bool,
}

impl Swapchain {
    /// Creates the swapchain (replacing `old`, which the caller destroys
    /// afterwards), or `Ok(None)` while the window has no area (minimized).
    pub fn new(p: &SwapchainParams<'_>, old: vk::SwapchainKHR) -> Result<Option<Self>, String> {
        let dev = p.device;
        // SAFETY: the surface and the physical device belong to the same
        // instance.
        let caps = unsafe {
            p.surface
                .loader
                .get_physical_device_surface_capabilities(dev.physical, p.surface.surface)
        }
        .map_err(|e| format!("vkGetPhysicalDeviceSurfaceCapabilitiesKHR failed: {e}"))?;
        let extent = choose_extent(&caps, p.drawable);
        if extent.width == 0 || extent.height == 0 {
            return Ok(None);
        }
        let copyable = p.transfer_src
            && caps
                .supported_usage_flags
                .contains(vk::ImageUsageFlags::TRANSFER_SRC);
        let usage = if copyable {
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC
        } else {
            vk::ImageUsageFlags::COLOR_ATTACHMENT
        };
        let families = [dev.graphics_family, dev.present_family];
        let concurrent = dev.graphics_family != dev.present_family;
        let mut info = vk::SwapchainCreateInfoKHR::default()
            .surface(p.surface.surface)
            .min_image_count(choose_image_count(&caps))
            .image_format(p.format.format)
            .image_color_space(p.format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(choose_composite_alpha(caps.supported_composite_alpha))
            .present_mode(p.present_mode)
            .clipped(true)
            .old_swapchain(old);
        if concurrent {
            info = info
                .image_sharing_mode(vk::SharingMode::CONCURRENT)
                .queue_family_indices(&families);
        }
        let loader = ash::khr::swapchain::Device::new(p.instance, &dev.device);
        let mut s = Self {
            device: dev.device.clone(),
            loader,
            handle: vk::SwapchainKHR::null(),
            extent,
            extent_from_window: caps.current_extent.width == u32::MAX,
            images: Vec::new(),
            views: Vec::new(),
            framebuffers: Vec::new(),
            copyable,
            render_finished: Vec::new(),
        };
        // SAFETY: valid create infos; each object is stored in `s` as soon
        // as it exists so dropping `s` on errors destroys it.
        unsafe {
            s.handle = s
                .loader
                .create_swapchain(&info, None)
                .map_err(|e| format!("vkCreateSwapchainKHR failed: {e}"))?;
            let images = s
                .loader
                .get_swapchain_images(s.handle)
                .map_err(|e| format!("vkGetSwapchainImagesKHR failed: {e}"))?;
            s.images.clone_from(&images);
            for image in images {
                let view = s
                    .device
                    .create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(p.format.format)
                            .subresource_range(
                                vk::ImageSubresourceRange::default()
                                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                                    .level_count(1)
                                    .layer_count(1),
                            ),
                        None,
                    )
                    .map_err(|e| format!("vkCreateImageView failed: {e}"))?;
                s.views.push(view);
                let attachments = [view];
                let fb = s
                    .device
                    .create_framebuffer(
                        &vk::FramebufferCreateInfo::default()
                            .render_pass(p.render_pass)
                            .attachments(&attachments)
                            .width(extent.width)
                            .height(extent.height)
                            .layers(1),
                        None,
                    )
                    .map_err(|e| format!("vkCreateFramebuffer failed: {e}"))?;
                s.framebuffers.push(fb);
                let sem = s
                    .device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(|e| format!("vkCreateSemaphore failed: {e}"))?;
                s.render_finished.push(sem);
            }
        }
        Ok(Some(s))
    }

    pub fn loader(&self) -> &ash::khr::swapchain::Device {
        &self.loader
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        // SAFETY: the owner waited for the device to be idle.
        unsafe {
            for &s in &self.render_finished {
                self.device.destroy_semaphore(s, None);
            }
            for &fb in &self.framebuffers {
                self.device.destroy_framebuffer(fb, None);
            }
            for &v in &self.views {
                self.device.destroy_image_view(v, None);
            }
            self.loader.destroy_swapchain(self.handle, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(format: vk::Format) -> vk::SurfaceFormatKHR {
        vk::SurfaceFormatKHR {
            format,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
        }
    }

    #[test]
    fn surface_format_prefers_8bit_unorm() {
        assert_eq!(
            choose_surface_format(&[
                fmt(vk::Format::B8G8R8A8_SRGB),
                fmt(vk::Format::R8G8B8A8_UNORM),
                fmt(vk::Format::B8G8R8A8_UNORM),
            ]),
            Some(fmt(vk::Format::B8G8R8A8_UNORM))
        );
        assert_eq!(
            choose_surface_format(&[
                fmt(vk::Format::B8G8R8A8_SRGB),
                fmt(vk::Format::R8G8B8A8_UNORM)
            ]),
            Some(fmt(vk::Format::R8G8B8A8_UNORM))
        );
        assert_eq!(
            choose_surface_format(&[fmt(vk::Format::UNDEFINED)]),
            Some(fmt(vk::Format::B8G8R8A8_UNORM))
        );
        assert_eq!(
            choose_surface_format(&[fmt(vk::Format::A2B10G10R10_UNORM_PACK32)]),
            Some(fmt(vk::Format::A2B10G10R10_UNORM_PACK32))
        );
        assert_eq!(choose_surface_format(&[]), None);
    }

    #[test]
    fn surface_format_avoids_srgb_encoding_and_other_color_spaces() {
        let in_space = |format, color_space| vk::SurfaceFormatKHR {
            format,
            color_space,
        };
        // a 10-bit UNORM format rather than an sRGB-encoded 8-bit one
        assert_eq!(
            choose_surface_format(&[
                fmt(vk::Format::B8G8R8A8_SRGB),
                fmt(vk::Format::A2B10G10R10_UNORM_PACK32),
            ]),
            Some(fmt(vk::Format::A2B10G10R10_UNORM_PACK32))
        );
        // 16-bit visuals, as GL gets on such displays
        assert_eq!(
            choose_surface_format(&[
                fmt(vk::Format::R8G8B8A8_SRGB),
                fmt(vk::Format::R5G6B5_UNORM_PACK16),
            ]),
            Some(fmt(vk::Format::R5G6B5_UNORM_PACK16))
        );
        // UNORM in an HDR color space would reinterpret the values
        let hdr = in_space(
            vk::Format::B8G8R8A8_UNORM,
            vk::ColorSpaceKHR::HDR10_ST2084_EXT,
        );
        assert_eq!(
            choose_surface_format(&[hdr, fmt(vk::Format::R8G8B8A8_UNORM)]),
            Some(fmt(vk::Format::R8G8B8A8_UNORM))
        );
        // an unlisted format that is not sRGB-encoded before sRGB ones
        assert_eq!(
            choose_surface_format(&[
                fmt(vk::Format::B8G8R8A8_SRGB),
                fmt(vk::Format::R16G16B16A16_SFLOAT),
            ]),
            Some(fmt(vk::Format::R16G16B16A16_SFLOAT))
        );
        // last resort: the first one
        assert_eq!(
            choose_surface_format(&[fmt(vk::Format::B8G8R8A8_SRGB), hdr]),
            Some(fmt(vk::Format::B8G8R8A8_SRGB))
        );
        assert!(is_srgb_encoded(vk::Format::A8B8G8R8_SRGB_PACK32));
        assert!(!is_srgb_encoded(vk::Format::B8G8R8A8_UNORM));
    }

    #[test]
    fn a_new_format_is_chosen_only_when_the_choice_changes() {
        let unorm = fmt(vk::Format::B8G8R8A8_UNORM);
        let both = [fmt(vk::Format::B8G8R8A8_SRGB), unorm];
        assert_eq!(changed_surface_format(unorm, &both), None);
        assert_eq!(changed_surface_format(unorm, &[both[1], both[0]]), None);
        // the surface dropped the format in use
        assert_eq!(
            changed_surface_format(unorm, &[fmt(vk::Format::R8G8B8A8_UNORM)]),
            Some(fmt(vk::Format::R8G8B8A8_UNORM))
        );
        // a better one appeared
        assert_eq!(
            changed_surface_format(fmt(vk::Format::R5G6B5_UNORM_PACK16), &both),
            Some(unorm)
        );
        // no format at all: keep the current one
        assert_eq!(changed_surface_format(unorm, &[]), None);
    }

    #[test]
    fn present_mode_follows_vsync() {
        use vk::PresentModeKHR as M;
        let all = [M::IMMEDIATE, M::FIFO, M::MAILBOX, M::FIFO_RELAXED];
        assert_eq!(choose_present_mode(true, &all), M::FIFO);
        assert_eq!(choose_present_mode(false, &all), M::MAILBOX);
        assert_eq!(
            choose_present_mode(false, &[M::FIFO, M::IMMEDIATE]),
            M::IMMEDIATE
        );
        assert_eq!(choose_present_mode(false, &[M::FIFO]), M::FIFO);
    }

    #[test]
    fn extent_comes_from_the_surface_or_the_window() {
        let mut caps = vk::SurfaceCapabilitiesKHR {
            current_extent: vk::Extent2D {
                width: 640,
                height: 480,
            },
            min_image_extent: vk::Extent2D {
                width: 1,
                height: 1,
            },
            max_image_extent: vk::Extent2D {
                width: 1000,
                height: 1000,
            },
            ..Default::default()
        };
        assert_eq!(choose_extent(&caps, (800, 600)), caps.current_extent);
        caps.current_extent = vk::Extent2D {
            width: u32::MAX,
            height: u32::MAX,
        };
        assert_eq!(
            choose_extent(&caps, (1200, 600)),
            vk::Extent2D {
                width: 1000,
                height: 600
            }
        );
    }

    #[test]
    fn image_count_is_min_plus_one_within_max() {
        let mut caps = vk::SurfaceCapabilitiesKHR {
            min_image_count: 2,
            max_image_count: 0,
            ..Default::default()
        };
        assert_eq!(choose_image_count(&caps), 3);
        caps.max_image_count = 2;
        assert_eq!(choose_image_count(&caps), 2);
    }

    #[test]
    fn composite_alpha_prefers_opaque() {
        use vk::CompositeAlphaFlagsKHR as C;
        assert_eq!(choose_composite_alpha(C::OPAQUE | C::INHERIT), C::OPAQUE);
        assert_eq!(
            choose_composite_alpha(C::INHERIT | C::PRE_MULTIPLIED),
            C::INHERIT
        );
        assert_eq!(
            choose_composite_alpha(C::POST_MULTIPLIED),
            C::POST_MULTIPLIED
        );
    }
}
