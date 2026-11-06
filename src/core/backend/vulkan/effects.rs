//! Batocera's theme shaders on the Vulkan backend (not an ES file): the
//! pointwise `screenshader` effects (`grayscale`, `negative`, `scanlines`)
//! and the read-back of the frame on display for the menu background
//! (`fadeShader`), with the results of the software renderer's
//! [`effects`](crate::core::renderer::effects) (see
//! `docs/porting/batocera-theme-rendering.md`).
//!
//! Effects are recorded after the frame's render pass, region by region in
//! their order, as the software renderer folds them into its present: the
//! region's pixels are copied (`vkCmdCopyImage`) from the frame's image
//! into a sampled image, and a second render pass (loading the frame)
//! draws the region back through `shaders/effect.frag`, which computes in
//! the software renderer's fixed point and reads its texel with
//! `texelFetch`. Everything stays on the GPU, in the frame's command
//! buffer. Nothing is created before a theme shows a screen effect; the
//! objects are destroyed when the effects are gone.
//!
//! The capture draws the display list on display again into an offscreen
//! image the size of the screen (unrotated), copies it into a host-visible
//! buffer and waits for it: a one-off when a menu opens, whose objects are
//! destroyed right after.

use ash::vk;

use super::context::find_memory_type;
use crate::core::backend::sdl::{screen_rect_to_window, window_to_screen};
use crate::core::renderer::effects::{ScreenEffect, ScreenEffectRegion};
use crate::core::renderer::{Geometry, Rect};

const VERT_SPV: &[u8] = include_bytes!("shaders/effect.vert.spv");
const FRAG_SPV: &[u8] = include_bytes!("shaders/effect.frag.spv");

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// The push constants of `effect.frag` (std430 layout, 48 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectConstants {
    pub param: [f32; 4],
    pub row: [f32; 4],
    pub origin: [i32; 2],
    pub kind: i32,
    pub pad: i32,
}

impl EffectConstants {
    /// The constants drawing `effect` over the window rectangle `r` (whose
    /// copy starts at texel `(0, 0)`), `row` from [`scanline_row`].
    pub fn new(effect: &ScreenEffect, r: Rect, row: [f32; 4]) -> Self {
        Self {
            param: effect_param(effect),
            row,
            origin: [r.x, r.y],
            kind: match effect {
                ScreenEffect::Grayscale { .. } => 0,
                ScreenEffect::Negative { .. } => 1,
                ScreenEffect::Scanlines { .. } => 2,
            },
            pad: 0,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `repr(C)` of 4-byte fields, no padding (48 bytes, checked
        // by the tests); `u8` has no alignment requirement.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast::<u8>(), size_of::<Self>()) }
    }
}

/// The `param` constant of an effect: the software renderer's fixed-point
/// factors (`ScreenEffectRegion::apply`), exact multiples of 1/256.
pub fn effect_param(effect: &ScreenEffect) -> [f32; 4] {
    match *effect {
        ScreenEffect::Grayscale { colorize } => {
            if colorize == 0 {
                [1.0, 1.0, 1.0, 0.0]
            } else {
                let k = |s: u32| (((colorize >> s) & 0xFF) + 1) as f32 / 256.0;
                [k(24), k(16), k(8), 0.0]
            }
        }
        ScreenEffect::Negative { saturation } | ScreenEffect::Scanlines { saturation } => {
            [(saturation * 256.0) as i32 as f32 / 256.0, 0.0, 0.0, 0.0]
        }
    }
}

/// The `row` constant: `dot(window pixel, row.xy) + row.z` (Vulkan's
/// top-left framebuffer origin) is the screen row of the pixel counted from
/// the bottom of the screen, whatever the `ScreenRotate`: the parity the
/// software renderer's `scanlines` uses.
pub fn scanline_row(g: &Geometry) -> [f32; 4] {
    // window_to_screen is affine: three points give its coefficients
    let row = |wx: i32, wy: i32| g.screen_height - 1 - window_to_screen(wx, wy, g).1;
    let k0 = row(0, 0);
    [
        (row(1, 0) - k0) as f32,
        (row(0, 1) - k0) as f32,
        k0 as f32,
        0.0,
    ]
}

/// The framebuffer rectangle an effect region covers: the region on the
/// screen, placed in the window, within the framebuffer.
pub fn region_rect(region: Rect, g: &Geometry, extent: vk::Extent2D) -> Rect {
    let screen = Rect::new(0, 0, g.screen_width, g.screen_height);
    let fb = Rect::new(0, 0, extent.width as i32, extent.height as i32);
    screen_rect_to_window(region.intersect(&screen), g).intersect(&fb)
}

/// The geometry a capture draws with: the screen alone, unrotated, so the
/// image read back is the screen's rows.
pub fn capture_geometry(g: &Geometry) -> Geometry {
    Geometry {
        window_width: g.screen_width,
        window_height: g.screen_height,
        screen_width: g.screen_width,
        screen_height: g.screen_height,
        screen_offset_x: 0,
        screen_offset_y: 0,
        screen_rotate: 0,
    }
}

/// Where the red, green and blue bytes of a pixel of `format` are, for the
/// 8-bit formats a capture reads back.
pub fn rgb_bytes(format: vk::Format) -> Option<[usize; 3]> {
    match format {
        vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB => Some([2, 1, 0]),
        vk::Format::R8G8B8A8_UNORM | vk::Format::R8G8B8A8_SRGB => Some([0, 1, 2]),
        // `0xAABBGGRR` words
        vk::Format::A8B8G8R8_UNORM_PACK32 | vk::Format::A8B8G8R8_SRGB_PACK32 => {
            Some(if cfg!(target_endian = "little") {
                [0, 1, 2]
            } else {
                [3, 2, 1]
            })
        }
        _ => None,
    }
}

/// A render pass over one color attachment of `format`: cleared (`load`
/// false, `swapBuffers`' `glClear`) or loaded, from `initial` to
/// `final_layout`. Its subpass dependencies are those of the painter's
/// render pass, whose frames end in `frames_end`: render passes differing
/// only in load operations and layouts are compatible (they use the same
/// framebuffers and pipelines), dependencies must be the same.
pub(super) fn create_render_pass(
    device: &ash::Device,
    format: vk::Format,
    load: bool,
    (initial, final_layout): (vk::ImageLayout, vk::ImageLayout),
    frames_end: vk::ImageLayout,
) -> Result<vk::RenderPass, vk::Result> {
    let attachment = [vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(if load {
            vk::AttachmentLoadOp::LOAD
        } else {
            vk::AttachmentLoadOp::CLEAR
        })
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(initial)
        .final_layout(final_layout)];
    let color_ref = [vk::AttachmentReference::default()
        .attachment(0)
        .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
    let subpass = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_ref)];
    // The swapchain image is acquired (semaphore waited at the color output
    // stage) before the layout transition. An image read back (offscreen
    // rendering) is copied by transfer commands recorded after the render
    // pass.
    let (out_stage, out_access) = if frames_end == vk::ImageLayout::TRANSFER_SRC_OPTIMAL {
        (
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_READ,
        )
    } else {
        (
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            vk::AccessFlags::empty(),
        )
    };
    let dependency = [
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(
                vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ),
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(out_stage)
            .dst_access_mask(out_access),
    ];
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachment)
        .subpasses(&subpass)
        .dependencies(&dependency);
    // SAFETY: valid create info on a live device.
    unsafe { device.create_render_pass(&info, None) }
}

pub(super) fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}

fn color_layers() -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)
}

fn barrier(
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src: vk::AccessFlags,
    dst: vk::AccessFlags,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(src)
        .dst_access_mask(dst)
        .old_layout(old)
        .new_layout(new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_range())
}

// ---------------------------------------------------------------------------
// Images

/// A device image with its memory and view.
#[derive(Default)]
pub(super) struct ImageBox {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

impl ImageBox {
    /// A `w x h` image of `format` for `usage`, in device memory when
    /// possible. On errors the objects created so far are destroyed.
    pub fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        format: vk::Format,
        (w, h): (u32, u32),
        usage: vk::ImageUsageFlags,
    ) -> Result<Self, vk::Result> {
        let mut b = Self::default();
        // SAFETY: valid create infos on a live device; every object is
        // recorded in `b` right away and destroyed on errors.
        let created = unsafe {
            (|| {
                let info = vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(format)
                    .extent(vk::Extent3D {
                        width: w,
                        height: h,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(usage)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .initial_layout(vk::ImageLayout::UNDEFINED);
                b.image = device.create_image(&info, None)?;
                let req = device.get_image_memory_requirements(b.image);
                let type_index = find_memory_type(
                    memory,
                    req.memory_type_bits,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                )
                .or_else(|| {
                    find_memory_type(
                        memory,
                        req.memory_type_bits,
                        vk::MemoryPropertyFlags::empty(),
                    )
                })
                .ok_or(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)?;
                b.memory = device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_index),
                    None,
                )?;
                device.bind_image_memory(b.image, b.memory, 0)?;
                b.view = device.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(b.image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(color_range()),
                    None,
                )?;
                Ok(())
            })()
        };
        match created {
            Ok(()) => Ok(b),
            Err(e) => {
                b.destroy(device);
                Err(e)
            }
        }
    }

    /// Destroys the objects (the GPU must be done with them; null handles
    /// are ignored).
    pub fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: as the caller guarantees.
        unsafe {
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
        *self = Self::default();
    }
}

/// A host-visible, host-coherent buffer the GPU copies into.
pub(super) struct ReadbackBuffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
}

impl ReadbackBuffer {
    pub fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
    ) -> Result<Self, vk::Result> {
        let mut b = Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
        };
        // SAFETY: valid create infos on a live device; the objects are
        // destroyed on errors.
        let created = unsafe {
            (|| {
                b.buffer = device.create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(size)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )?;
                let req = device.get_buffer_memory_requirements(b.buffer);
                let type_index = find_memory_type(
                    memory,
                    req.memory_type_bits,
                    vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                )
                .ok_or(vk::Result::ERROR_OUT_OF_HOST_MEMORY)?;
                b.memory = device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_index),
                    None,
                )?;
                device.bind_buffer_memory(b.buffer, b.memory, 0)
            })()
        };
        match created {
            Ok(()) => Ok(b),
            Err(e) => {
                b.destroy(device);
                Err(e)
            }
        }
    }

    pub fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the GPU is done with the buffer; null handles are ignored.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
        self.buffer = vk::Buffer::null();
        self.memory = vk::DeviceMemory::null();
    }
}

/// Records the copy of the `w x h` image `image`, drawn by a render pass
/// that left it in `COLOR_ATTACHMENT_OPTIMAL`, into `buffer`, visible to
/// the host once the command buffer completed.
pub(super) fn record_readback(
    device: &ash::Device,
    cb: vk::CommandBuffer,
    image: vk::Image,
    buffer: vk::Buffer,
    (w, h): (u32, u32),
) {
    // SAFETY: the command buffer is recording, outside a render pass; the
    // image and the buffer are live, the buffer holds `w * h` 4-byte texels.
    unsafe {
        device.cmd_pipeline_barrier(
            cb,
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier(
                image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            )],
        );
        device.cmd_copy_image_to_buffer(
            cb,
            image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            buffer,
            &[vk::BufferImageCopy::default()
                .image_subresource(color_layers())
                .image_extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                })],
        );
        device.cmd_pipeline_barrier(
            cb,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &[vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)],
            &[],
            &[],
        );
    }
}

// ---------------------------------------------------------------------------
// Effect pass

/// The GPU objects of the screen effects, created when a theme first shows
/// one.
pub(super) struct EffectPass {
    device: ash::Device,
    memory: vk::PhysicalDeviceMemoryProperties,
    format: vk::Format,
    /// The layout frames end in (the painter's render pass).
    final_layout: vk::ImageLayout,
    /// Loads the frame, ends in `final_layout`.
    render_pass: vk::RenderPass,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    modules: [vk::ShaderModule; 2],
    pipeline: vk::Pipeline,
    sampler: vk::Sampler,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    /// The copy of a region (grown on demand).
    copy: ImageBox,
    copy_size: (u32, u32),
    barriers: Vec<vk::ImageMemoryBarrier<'static>>,
}

impl EffectPass {
    pub fn new(
        device: &ash::Device,
        memory: vk::PhysicalDeviceMemoryProperties,
        format: vk::Format,
        final_layout: vk::ImageLayout,
    ) -> Result<Self, vk::Result> {
        let mut p = Self {
            device: device.clone(),
            memory,
            format,
            final_layout,
            render_pass: vk::RenderPass::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            modules: [vk::ShaderModule::null(); 2],
            pipeline: vk::Pipeline::null(),
            sampler: vk::Sampler::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            copy: ImageBox::default(),
            copy_size: (0, 0),
            barriers: Vec::with_capacity(2),
        };
        // On errors `p` is dropped, destroying what was created so far.
        p.create_objects()?;
        Ok(p)
    }

    fn create_objects(&mut self) -> Result<(), vk::Result> {
        let d = &self.device;
        self.render_pass = create_render_pass(
            d,
            self.format,
            true,
            (vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, self.final_layout),
            self.final_layout,
        )?;
        // SAFETY (whole body): valid create infos on a live device; each
        // handle is stored in `self` as soon as it exists.
        unsafe {
            let binding = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
            self.set_layout = d.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding),
                None,
            )?;
            let push = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)
                .offset(0)
                .size(size_of::<EffectConstants>() as u32)];
            let set_layouts = [self.set_layout];
            self.layout = d.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&push),
                None,
            )?;
            for (i, spv) in [VERT_SPV, FRAG_SPV].into_iter().enumerate() {
                let code = ash::util::read_spv(&mut std::io::Cursor::new(spv))
                    .map_err(|_| vk::Result::ERROR_INVALID_SHADER_NV)?;
                self.modules[i] = d.create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(&code),
                    None,
                )?;
            }
            self.sampler = d.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::NEAREST)
                    .min_filter(vk::Filter::NEAREST)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )?;
            let sizes = [vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)];
            self.pool = d.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(1)
                    .pool_sizes(&sizes),
                None,
            )?;
            self.set = d.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&set_layouts),
            )?[0];

            let stages = [
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::VERTEX)
                    .module(self.modules[0])
                    .name(c"main"),
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::FRAGMENT)
                    .module(self.modules[1])
                    .name(c"main"),
            ];
            let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
            let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
            let viewport = vk::PipelineViewportStateCreateInfo::default()
                .viewport_count(1)
                .scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default()
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(vk::CullModeFlags::NONE)
                .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
                .line_width(1.0);
            let multisample = vk::PipelineMultisampleStateCreateInfo::default()
                .rasterization_samples(vk::SampleCountFlags::TYPE_1);
            // The region's pixels are replaced; alpha stays 1.
            let attachment = [vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(false)
                .color_write_mask(
                    vk::ColorComponentFlags::R
                        | vk::ColorComponentFlags::G
                        | vk::ColorComponentFlags::B,
                )];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
            let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
            let info = vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&assembly)
                .viewport_state(&viewport)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .color_blend_state(&blend)
                .dynamic_state(&dynamic)
                .layout(self.layout)
                .render_pass(self.render_pass)
                .subpass(0);
            self.pipeline = d
                .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
                .map_err(|(_, e)| e)?[0];
        }
        Ok(())
    }

    /// Makes the copy image at least `w x h`. A larger one replaces it
    /// once the GPU is done with every frame (a rare stall: the largest
    /// region so far only grows).
    fn ensure_copy(&mut self, w: u32, h: u32) -> Result<(), vk::Result> {
        if w <= self.copy_size.0 && h <= self.copy_size.1 {
            return Ok(());
        }
        let size = (w.max(self.copy_size.0), h.max(self.copy_size.1));
        if self.copy.image != vk::Image::null() {
            // SAFETY: plain wait on a live device.
            unsafe { self.device.device_wait_idle() }?;
            self.copy.destroy(&self.device);
            self.copy_size = (0, 0);
        }
        self.copy = ImageBox::new(
            &self.device,
            &self.memory,
            self.format,
            size,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
        )?;
        self.copy_size = size;
        let image_info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(self.copy.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info);
        // SAFETY: no pending command buffer uses the set (first image, or
        // the device was waited for above).
        unsafe { self.device.update_descriptor_sets(&[write], &[]) };
        Ok(())
    }

    /// Records `effects`, in order, over `target`, the image of
    /// `framebuffer` (`extent` large) holding the frame drawn for `g`, left
    /// in the painter's final layout by its render pass; and leaves it in
    /// that layout.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        cb: vk::CommandBuffer,
        target: vk::Image,
        framebuffer: vk::Framebuffer,
        extent: vk::Extent2D,
        g: &Geometry,
        effects: &[ScreenEffectRegion],
    ) -> Result<(), vk::Result> {
        let (mut w, mut h) = (0, 0);
        for e in effects {
            let r = region_rect(e.rect, g, extent);
            if !r.is_empty() {
                (w, h) = (w.max(r.w as u32), h.max(r.h as u32));
            }
        }
        if w == 0 {
            return Ok(());
        }
        self.ensure_copy(w, h)?;
        let row = scanline_row(g);
        let d = &self.device;
        for e in effects {
            let r = region_rect(e.rect, g, extent);
            if r.is_empty() {
                continue;
            }
            let area = vk::Rect2D {
                offset: vk::Offset2D { x: r.x, y: r.y },
                extent: vk::Extent2D {
                    width: r.w as u32,
                    height: r.h as u32,
                },
            };
            // the frame's pixels of the region into the copy image (whose
            // previous contents, possibly read by the frame before, are
            // discarded)
            self.barriers.clear();
            self.barriers.push(barrier(
                target,
                self.final_layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            ));
            self.barriers.push(barrier(
                self.copy.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::TRANSFER_WRITE,
            ));
            // SAFETY (block): the command buffer is recording, outside a
            // render pass; the images, the framebuffer and the pipeline are
            // live; the region lies within both images.
            unsafe {
                d.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                        | vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &self.barriers,
                );
                d.cmd_copy_image(
                    cb,
                    target,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    self.copy.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::ImageCopy::default()
                        .src_subresource(color_layers())
                        .src_offset(vk::Offset3D {
                            x: r.x,
                            y: r.y,
                            z: 0,
                        })
                        .dst_subresource(color_layers())
                        .extent(vk::Extent3D {
                            width: r.w as u32,
                            height: r.h as u32,
                            depth: 1,
                        })],
                );
                self.barriers.clear();
                self.barriers.push(barrier(
                    target,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::AccessFlags::empty(),
                    vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                ));
                self.barriers.push(barrier(
                    self.copy.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ,
                ));
                d.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                        | vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &self.barriers,
                );

                // drawn back through the effect
                d.cmd_begin_render_pass(
                    cb,
                    &vk::RenderPassBeginInfo::default()
                        .render_pass(self.render_pass)
                        .framebuffer(framebuffer)
                        .render_area(area),
                    vk::SubpassContents::INLINE,
                );
                d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
                d.cmd_bind_descriptor_sets(
                    cb,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.layout,
                    0,
                    &[self.set],
                    &[],
                );
                d.cmd_set_viewport(
                    cb,
                    0,
                    &[vk::Viewport {
                        x: r.x as f32,
                        y: r.y as f32,
                        width: r.w as f32,
                        height: r.h as f32,
                        min_depth: 0.0,
                        max_depth: 1.0,
                    }],
                );
                d.cmd_set_scissor(cb, 0, &[area]);
                let constants = EffectConstants::new(&e.effect, r, row);
                d.cmd_push_constants(
                    cb,
                    self.layout,
                    vk::ShaderStageFlags::FRAGMENT,
                    0,
                    constants.bytes(),
                );
                d.cmd_draw(cb, 4, 1, 0, 0);
                d.cmd_end_render_pass(cb);
            }
        }
        Ok(())
    }

    /// Bytes of GPU memory held (the copy image's texels; tests).
    #[cfg(test)]
    pub fn copy_bytes(&self) -> u64 {
        u64::from(self.copy_size.0) * u64::from(self.copy_size.1) * 4
    }
}

impl Drop for EffectPass {
    fn drop(&mut self) {
        let d = &self.device;
        self.copy.destroy(d);
        // SAFETY: the owner waited for the GPU to be done with the objects;
        // null handles (partially built pass) are ignored.
        unsafe {
            d.destroy_pipeline(self.pipeline, None);
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_sampler(self.sampler, None);
            for m in self.modules {
                d.destroy_shader_module(m, None);
            }
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_render_pass(self.render_pass, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(rotate: i32) -> Geometry {
        Geometry {
            window_width: 30,
            window_height: 26,
            screen_width: 16,
            screen_height: 12,
            screen_offset_x: 3,
            screen_offset_y: 5,
            screen_rotate: rotate,
        }
    }

    #[test]
    fn scanline_rows_follow_the_screen_for_every_rotation() {
        for rotate in 0..4 {
            let g = geometry(rotate);
            let k = scanline_row(&g);
            for sy in 0..g.screen_height {
                for sx in 0..g.screen_width {
                    let w = screen_rect_to_window(Rect::new(sx, sy, 1, 1), &g);
                    let row = k[0] * w.x as f32 + k[1] * w.y as f32 + k[2];
                    assert_eq!(
                        row as i32,
                        g.screen_height - 1 - sy,
                        "rotate {rotate}, ({sx}, {sy})"
                    );
                }
            }
        }
    }

    #[test]
    fn regions_are_placed_on_the_screen_in_the_framebuffer() {
        let extent = vk::Extent2D {
            width: 30,
            height: 26,
        };
        let g = geometry(0);
        assert_eq!(
            region_rect(Rect::new(2, 1, 4, 3), &g, extent),
            Rect::new(5, 6, 4, 3)
        );
        // the part off the screen is left alone (the window's border)
        assert_eq!(
            region_rect(Rect::new(-10, 0, 12, 1), &g, extent),
            Rect::new(3, 5, 2, 1)
        );
        let g = geometry(1);
        assert_eq!(
            region_rect(Rect::new(2, 1, 4, 3), &g, extent),
            screen_rect_to_window(Rect::new(2, 1, 4, 3), &g)
        );
        // and within the framebuffer
        let small = vk::Extent2D {
            width: 6,
            height: 7,
        };
        assert_eq!(
            region_rect(Rect::new(0, 0, 16, 12), &geometry(0), small),
            Rect::new(3, 5, 3, 2)
        );
    }

    #[test]
    fn constants_match_the_software_fixed_point() {
        assert_eq!(size_of::<EffectConstants>(), 48);
        assert_eq!(
            effect_param(&ScreenEffect::Grayscale { colorize: 0 }),
            [1.0, 1.0, 1.0, 0.0]
        );
        assert_eq!(
            effect_param(&ScreenEffect::Grayscale {
                colorize: 0xFF7F_00FF
            }),
            [1.0, 0.5, 1.0 / 256.0, 0.0]
        );
        assert_eq!(
            effect_param(&ScreenEffect::Scanlines { saturation: 0.3 })[0],
            76.0 / 256.0
        );
        let c = EffectConstants::new(
            &ScreenEffect::Negative { saturation: 1.0 },
            Rect::new(7, 9, 3, 3),
            [1.0, 2.0, 3.0, 0.0],
        );
        assert_eq!((c.origin, c.kind, c.param[0]), ([7, 9], 1, 1.0));
        let b = c.bytes();
        assert_eq!(b.len(), 48);
        assert_eq!(&b[32..36], &7i32.to_ne_bytes());
        assert_eq!(&b[40..44], &1i32.to_ne_bytes());
    }

    #[test]
    fn captures_draw_the_screen_alone() {
        let g = capture_geometry(&geometry(3));
        assert_eq!((g.window_width, g.window_height), (16, 12));
        assert_eq!(
            (g.screen_offset_x, g.screen_offset_y, g.screen_rotate),
            (0, 0, 0)
        );
        assert_eq!(rgb_bytes(vk::Format::B8G8R8A8_UNORM), Some([2, 1, 0]));
        assert_eq!(rgb_bytes(vk::Format::R8G8B8A8_UNORM), Some([0, 1, 2]));
        assert_eq!(rgb_bytes(vk::Format::A2B10G10R10_UNORM_PACK32), None);
    }
}
