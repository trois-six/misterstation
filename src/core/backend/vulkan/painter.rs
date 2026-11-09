//! The drawing half of the Vulkan backend, independent of where frames go
//! (a swapchain image, or an offscreen image in tests): render pass,
//! pipelines, textures, per-frame command buffers and vertex buffers.
//!
//! Frame protocol: [`Painter::begin_frame`] (waits for the frame slot's
//! previous submission and destroys the textures no frame in flight can
//! still use), [`Painter::record`] (texture uploads, then the render pass
//! drawing the display list), optional extra commands from the caller (the
//! screen effects: [`Painter::record_screen_effects`]), then
//! [`Painter::submit`].

#![allow(unsafe_code)]

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use ash::vk;
use log::{error, warn};

use super::context::{DeviceBox, find_memory_type};
use super::effects::{
    self, EffectPass, ImageBox, ReadbackBuffer, create_render_pass, record_readback,
};
use super::{
    Batch, GpuVertex, PipelineKey, RgbaUpload, Shader, build_batches, convert_blend_factor,
    projection, sampler_index, scissor_rect, shader_for, texel_bytes, texture_format, viewport,
};
use crate::core::renderer::effects::ScreenEffectRegion;
use crate::core::renderer::{
    Blend, DisplayList, Geometry, GpuHandle, ListCmd, Pixels, Primitive, Rect, Texture, TextureType,
};

/// Frames recorded while the GPU may still be drawing the previous one.
pub(super) const FRAMES_IN_FLIGHT: usize = 2;

/// Descriptor sets per descriptor pool (one set per live texture).
const SETS_PER_POOL: u32 = 64;

/// Staging buffers above this size are released once their frame is done
/// (large images are uploaded once; keep the steady state small).
const STAGING_KEEP: u64 = 4 << 20;

/// Smallest host buffer allocation.
const MIN_HOST_BUFFER: u64 = 64 << 10;

/// Texture uploads start at multiples of this in the staging buffer
/// (`bufferOffset` must be a multiple of 4 and of the texel size).
const UPLOAD_ALIGN: u64 = 16;

/// Blend pairs created up front: ES's default alpha blending for every
/// shader and primitive, and `ComponentList`'s selector bar (an inverting
/// rectangle followed by an additive one). Other pairs are created on first
/// use.
const PREWARM: [PipelineKey; 9] = {
    const fn k(shader: Shader, prim: Primitive, src: Blend, dst: Blend) -> PipelineKey {
        PipelineKey {
            shader,
            prim,
            src,
            dst,
        }
    }
    use Blend::{One, OneMinusDstColor, OneMinusSrcAlpha, SrcAlpha, Zero};
    use Primitive::{Lines, TriangleStrip};
    [
        k(Shader::Color, TriangleStrip, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Rgba, TriangleStrip, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Alpha, TriangleStrip, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Color, Lines, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Rgba, Lines, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Alpha, Lines, SrcAlpha, OneMinusSrcAlpha),
        k(Shader::Color, TriangleStrip, OneMinusDstColor, Zero),
        k(Shader::Color, TriangleStrip, One, One),
        k(Shader::Rgba, TriangleStrip, One, One),
    ]
};

const VERT_SPV: &[u8] = include_bytes!("shaders/es.vert.spv");
const FRAG_COLOR_SPV: &[u8] = include_bytes!("shaders/es_color.frag.spv");
const FRAG_RGBA_SPV: &[u8] = include_bytes!("shaders/es_rgba.frag.spv");
const FRAG_ALPHA_SPV: &[u8] = include_bytes!("shaders/es_alpha.frag.spv");

static NEXT_PAINTER_ID: AtomicU64 = AtomicU64::new(1);

/// Texture slot marking a texture that can't be created (empty or larger
/// than the device allows): its draws are skipped without retrying.
const INVALID_SLOT: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// Texture handles

/// A texture's slot in [`Painter::textures`]. Dropping it (with the last
/// [`Texture`] referencing it) only queues the slot: frames in flight may
/// still sample the image.
struct Slot {
    index: u32,
    /// The painter (device) the slot belongs to.
    painter: u64,
    graveyard: Rc<RefCell<Vec<u32>>>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if self.index != INVALID_SLOT {
            self.graveyard.borrow_mut().push(self.index);
        }
    }
}

/// The [`GpuHandle`] stored in a [`Texture`]. Shared so the version can be
/// bumped (by replacing the handle) without freeing the image.
struct VkTexture(Rc<Slot>);

impl GpuHandle for VkTexture {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// GPU objects of one texture.
struct GpuTexture {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    set: vk::DescriptorSet,
    pool: usize,
    /// Batocera's rendering: the set sampling the image with `GL_LINEAR`
    /// both ways (null until the texture is first drawn so), and its pool.
    smooth_set: vk::DescriptorSet,
    smooth_pool: usize,
    width: u32,
    height: u32,
}

/// A pending upload: `cmds[cmd]`'s texture into `slot`, from `offset` in
/// the staging buffer.
struct Upload {
    cmd: usize,
    slot: u32,
    offset: u64,
    /// Re-upload of an image possibly read by a frame in flight: only
    /// `region` is copied, the rest of the image is kept.
    update: bool,
    /// The texels copied (the whole image for a new texture).
    region: Rect,
    /// The texels of `region`, packed: a pending update of a released
    /// texture ([`Texture::take_pending`]); `None`: read from the
    /// texture's texels.
    piece: Option<Pixels>,
}

// ---------------------------------------------------------------------------
// Host-visible buffers

/// A persistently mapped, host-coherent buffer that grows on demand.
struct HostBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    ptr: *mut u8,
    usage: vk::BufferUsageFlags,
}

impl HostBuffer {
    fn new(usage: vk::BufferUsageFlags) -> Self {
        Self {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            size: 0,
            ptr: std::ptr::null_mut(),
            usage,
        }
    }

    /// Makes room for `size` bytes. The previous buffer is freed, so the
    /// GPU must be done with it (its frame's fence was waited on).
    fn ensure(
        &mut self,
        device: &ash::Device,
        props: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
    ) -> Result<(), vk::Result> {
        if size <= self.size {
            return Ok(());
        }
        self.release(device);
        let size = size.max(MIN_HOST_BUFFER).next_power_of_two();
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(self.usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: valid create infos on a live device; every object is
        // recorded in `self` right away so `release` frees it on errors.
        unsafe {
            self.buffer = device.create_buffer(&info, None)?;
            let req = device.get_buffer_memory_requirements(self.buffer);
            let host =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            // A host-visible, host-coherent type always exists (Vulkan 1.0
            // section 10.2).
            let type_index = find_memory_type(props, req.memory_type_bits, host)
                .ok_or(vk::Result::ERROR_OUT_OF_HOST_MEMORY)?;
            let alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(type_index);
            self.memory = device.allocate_memory(&alloc, None)?;
            device.bind_buffer_memory(self.buffer, self.memory, 0)?;
            self.ptr = device
                .map_memory(self.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())?
                .cast();
        }
        self.size = size;
        Ok(())
    }

    fn release(&mut self, device: &ash::Device) {
        // SAFETY: the GPU is done with the buffer (see `ensure`); null
        // handles are ignored by vkDestroy*/vkFree*.
        unsafe {
            device.destroy_buffer(self.buffer, None);
            device.free_memory(self.memory, None);
        }
        *self = Self::new(self.usage);
    }

    /// The mapped bytes `[offset, offset + len)`.
    fn bytes(&mut self, offset: u64, len: usize) -> &mut [u8] {
        if len == 0 {
            // `ptr` is null before the first `ensure`
            return &mut [];
        }
        assert!(offset + len as u64 <= self.size);
        // SAFETY: the range lies within the mapped allocation (asserted),
        // which nothing else accesses while `self` is borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(offset as usize), len) }
    }
}

/// Per frame-in-flight resources.
struct Frame {
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    vertices: HostBuffer,
    staging: HostBuffer,
}

// ---------------------------------------------------------------------------
// Painter

/// What a frame needs from the state last bound, to skip redundant calls.
#[derive(Default)]
struct Bound {
    pipeline: Option<vk::Pipeline>,
    set: Option<vk::DescriptorSet>,
    scissor: Option<Rect>,
}

pub(super) struct Painter {
    device: ash::Device,
    memory: vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    max_image_dimension: u32,
    id: u64,
    /// The format of the images drawn into, and the layout the render
    /// pass leaves them in.
    format: vk::Format,
    final_layout: vk::ImageLayout,
    pub render_pass: vk::RenderPass,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    /// Vertex shader, then the fragment shaders indexed by [`Shader`].
    modules: [vk::ShaderModule; 4],
    pipelines: Vec<(PipelineKey, vk::Pipeline)>,
    /// Indexed by [`sampler_index`].
    samplers: [vk::Sampler; 6],
    /// Descriptor pools and their free set count.
    pools: Vec<(vk::DescriptorPool, u32)>,
    textures: Vec<Option<GpuTexture>>,
    free_slots: Vec<u32>,
    graveyard: Rc<RefCell<Vec<u32>>>,
    /// Slots dropped at the start of the frame numbered `.0`.
    dying: Vec<(u64, u32)>,
    frames: Vec<Frame>,
    /// Number of the frame being recorded.
    frame: u64,
    rgba_upload: RgbaUpload,
    // Scratch, reused every frame.
    verts: Vec<GpuVertex>,
    batches: Vec<Batch>,
    sets: Vec<vk::DescriptorSet>,
    uploads: Vec<Upload>,
    barriers: Vec<vk::ImageMemoryBarrier<'static>>,
    /// The screen effects' objects, while a theme shows effects.
    effects: Option<EffectPass>,
    /// Setting the effects up failed: not retried (the frames are shown
    /// without them).
    effects_failed: bool,
}

impl Painter {
    /// Render pass for `format` images ending in `final_layout`, shaders,
    /// samplers, frame resources and the usual pipelines.
    pub fn new(
        dev: &DeviceBox,
        format: vk::Format,
        final_layout: vk::ImageLayout,
    ) -> Result<Self, String> {
        let device = dev.device.clone();
        let mut p = Self {
            device,
            memory: dev.memory,
            queue: dev.graphics_queue,
            max_image_dimension: dev.max_image_dimension,
            id: NEXT_PAINTER_ID.fetch_add(1, Ordering::Relaxed),
            format,
            final_layout,
            render_pass: vk::RenderPass::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            modules: [vk::ShaderModule::null(); 4],
            pipelines: Vec::new(),
            samplers: [vk::Sampler::null(); 6],
            pools: Vec::new(),
            textures: Vec::new(),
            free_slots: Vec::new(),
            graveyard: Rc::new(RefCell::new(Vec::new())),
            dying: Vec::new(),
            frames: Vec::new(),
            frame: 0,
            rgba_upload: RgbaUpload::choose(dev.bgra_sampled, cfg!(target_endian = "little")),
            verts: Vec::new(),
            batches: Vec::new(),
            sets: Vec::new(),
            uploads: Vec::new(),
            barriers: Vec::new(),
            effects: None,
            effects_failed: false,
        };
        // On errors `p` is dropped, destroying what was created so far.
        p.create_objects(format, final_layout, dev.graphics_family)
            .map_err(|e| format!("Vulkan setup failed: {e}"))?;
        for key in PREWARM {
            p.pipeline(key)
                .map_err(|e| format!("vkCreateGraphicsPipelines failed: {e}"))?;
        }
        Ok(p)
    }

    fn create_objects(
        &mut self,
        format: vk::Format,
        final_layout: vk::ImageLayout,
        family: u32,
    ) -> Result<(), vk::Result> {
        let d = &self.device;
        // SAFETY: (whole body) valid create infos on a live device; each
        // handle is stored in `self` as soon as it exists.
        unsafe {
            // swapBuffers' glClear: the whole window is cleared to black.
            self.render_pass = create_render_pass(
                d,
                format,
                false,
                (vk::ImageLayout::UNDEFINED, final_layout),
                final_layout,
            )?;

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
                .stage_flags(vk::ShaderStageFlags::VERTEX)
                .offset(0)
                .size(64)];
            let set_layouts = [self.set_layout];
            self.layout = d.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&push),
                None,
            )?;

            for (i, spv) in [VERT_SPV, FRAG_COLOR_SPV, FRAG_RGBA_SPV, FRAG_ALPHA_SPV]
                .into_iter()
                .enumerate()
            {
                let code = ash::util::read_spv(&mut std::io::Cursor::new(spv))
                    .map_err(|_| vk::Result::ERROR_INVALID_SHADER_NV)?;
                self.modules[i] = d.create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(&code),
                    None,
                )?;
            }

            // GL_TEXTURE_MAG_FILTER is always GL_NEAREST in ES; the
            // minification filter follows the texture's `linear` flag.
            // Batocera's rendering filters some draws with GL_LINEAR both
            // ways (`smooth`, the last two samplers).
            // maxLod 0.25 keeps the min/mag distinction of an unmipmapped
            // GL texture (with 0, every lookup counts as magnified).
            for (linear, smooth) in [(false, false), (true, false), (true, true)] {
                for repeat in [false, true] {
                    let address = if repeat {
                        vk::SamplerAddressMode::REPEAT
                    } else {
                        vk::SamplerAddressMode::CLAMP_TO_EDGE
                    };
                    let info = vk::SamplerCreateInfo::default()
                        .mag_filter(if smooth {
                            vk::Filter::LINEAR
                        } else {
                            vk::Filter::NEAREST
                        })
                        .min_filter(if linear {
                            vk::Filter::LINEAR
                        } else {
                            vk::Filter::NEAREST
                        })
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .address_mode_u(address)
                        .address_mode_v(address)
                        .address_mode_w(address)
                        .min_lod(0.0)
                        .max_lod(0.25);
                    self.samplers[sampler_index(linear, repeat, smooth)] =
                        d.create_sampler(&info, None)?;
                }
            }

            for _ in 0..FRAMES_IN_FLIGHT {
                let mut frame = Frame {
                    pool: vk::CommandPool::null(),
                    cmd: vk::CommandBuffer::null(),
                    fence: vk::Fence::null(),
                    vertices: HostBuffer::new(vk::BufferUsageFlags::VERTEX_BUFFER),
                    staging: HostBuffer::new(vk::BufferUsageFlags::TRANSFER_SRC),
                };
                let created = (|| {
                    frame.pool = d.create_command_pool(
                        &vk::CommandPoolCreateInfo::default()
                            .flags(vk::CommandPoolCreateFlags::TRANSIENT)
                            .queue_family_index(family),
                        None,
                    )?;
                    frame.cmd = d.allocate_command_buffers(
                        &vk::CommandBufferAllocateInfo::default()
                            .command_pool(frame.pool)
                            .level(vk::CommandBufferLevel::PRIMARY)
                            .command_buffer_count(1),
                    )?[0];
                    frame.fence = d.create_fence(
                        &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                        None,
                    )?;
                    Ok(())
                })();
                self.frames.push(frame);
                created?;
            }
        }
        Ok(())
    }

    /// The pipeline for `key`, created on first use.
    fn pipeline(&mut self, key: PipelineKey) -> Result<vk::Pipeline, vk::Result> {
        if let Some(&(_, p)) = self.pipelines.iter().find(|(k, _)| *k == key) {
            return Ok(p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.modules[0])
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.modules[1 + key.shader as usize])
                .name(c"main"),
        ];
        let bindings = [vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(std::mem::size_of::<GpuVertex>() as u32)
            .input_rate(vk::VertexInputRate::VERTEX)];
        let attributes = [
            vk::VertexInputAttributeDescription::default()
                .location(0)
                .binding(0)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .location(1)
                .binding(0)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(8),
            // glVertexAttribPointer(..., 4, GL_UNSIGNED_BYTE, GL_TRUE, ...)
            vk::VertexInputAttributeDescription::default()
                .location(2)
                .binding(0)
                .format(vk::Format::R8G8B8A8_UNORM)
                .offset(16),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);
        let assembly =
            vk::PipelineInputAssemblyStateCreateInfo::default().topology(match key.prim {
                Primitive::TriangleStrip => vk::PrimitiveTopology::TRIANGLE_STRIP,
                Primitive::Lines => vk::PrimitiveTopology::LINE_LIST,
            });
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
        // glBlendFunc applies to every channel. Alpha is not written: the
        // framebuffer's alpha stays 1, as the software backend assumes for
        // DST_ALPHA factors.
        let (src, dst) = (convert_blend_factor(key.src), convert_blend_factor(key.dst));
        let attachment = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(src)
            .dst_color_blend_factor(dst)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(src)
            .dst_alpha_blend_factor(dst)
            .alpha_blend_op(vk::BlendOp::ADD)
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
        // SAFETY: `info` and what it points to outlive the call.
        let pipeline = unsafe {
            self.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
        }
        .map_err(|(_, e)| e)?[0];
        self.pipelines.push((key, pipeline));
        Ok(pipeline)
    }

    /// Waits until the GPU is done with this frame slot's previous use, and
    /// destroys the textures no frame in flight can use anymore.
    pub fn begin_frame(&mut self) -> Result<usize, String> {
        let slot = (self.frame % FRAMES_IN_FLIGHT as u64) as usize;
        let f = &mut self.frames[slot];
        // SAFETY: the fence belongs to this device.
        unsafe { self.device.wait_for_fences(&[f.fence], true, u64::MAX) }
            .map_err(|e| format!("vkWaitForFences failed: {e}"))?;
        if f.staging.size > STAGING_KEEP {
            f.staging.release(&self.device);
        }
        self.collect_garbage();
        Ok(slot)
    }

    /// Destroys the textures dropped before the previous frame was
    /// recorded: frame `n - 2` (the last one able to sample them) is
    /// complete once slot `n % 2` was waited for. Textures dropped since
    /// then wait for the next frames.
    fn collect_garbage(&mut self) {
        let frame = self.frame;
        let mut i = 0;
        while i < self.dying.len() {
            if self.dying[i].0 < frame {
                let (_, slot) = self.dying.swap_remove(i);
                self.destroy_texture(slot);
            } else {
                i += 1;
            }
        }
        self.dying
            .extend(self.graveyard.borrow_mut().drain(..).map(|s| (frame, s)));
    }

    fn destroy_texture(&mut self, slot: u32) {
        let Some(t) = self.textures.get_mut(slot as usize).and_then(Option::take) else {
            return;
        };
        let pool = &mut self.pools[t.pool];
        // SAFETY: no frame in flight uses the texture anymore (see
        // `collect_garbage`); the set comes from `pool`, created with
        // FREE_DESCRIPTOR_SET.
        unsafe {
            let _ = self.device.free_descriptor_sets(pool.0, &[t.set]);
            self.device.destroy_image_view(t.view, None);
            self.device.destroy_image(t.image, None);
            self.device.free_memory(t.memory, None);
        }
        pool.1 += 1;
        if t.smooth_set != vk::DescriptorSet::null() {
            let pool = &mut self.pools[t.smooth_pool];
            // SAFETY: as above.
            unsafe {
                let _ = self.device.free_descriptor_sets(pool.0, &[t.smooth_set]);
            }
            pool.1 += 1;
        }
        self.free_slots.push(slot);
    }

    /// The texture's slot in this painter, if it has one, with the version
    /// it holds.
    fn slot_of(&self, tex: &Texture) -> Option<(u32, Rc<Slot>)> {
        let handle = tex.gpu_handle();
        handle.as_ref().and_then(|(version, h)| {
            h.as_any()
                .downcast_ref::<VkTexture>()
                .filter(|t| t.0.painter == self.id)
                .map(|t| (*version, t.0.clone()))
        })
    }

    /// A descriptor set from a pool with room, adding a pool when all are
    /// full.
    fn allocate_set(&mut self) -> Result<(vk::DescriptorSet, usize), vk::Result> {
        let layouts = [self.set_layout];
        for (i, pool) in self.pools.iter_mut().enumerate().rev() {
            if pool.1 == 0 {
                continue;
            }
            let info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(pool.0)
                .set_layouts(&layouts);
            // SAFETY: valid allocate info on a live device.
            match unsafe { self.device.allocate_descriptor_sets(&info) } {
                Ok(sets) => {
                    pool.1 -= 1;
                    return Ok((sets[0], i));
                }
                Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => {
                    pool.1 = 0;
                }
                Err(e) => return Err(e),
            }
        }
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(SETS_PER_POOL)];
        let info = vk::DescriptorPoolCreateInfo::default()
            .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
            .max_sets(SETS_PER_POOL)
            .pool_sizes(&sizes);
        // SAFETY: valid create info on a live device.
        let pool = unsafe { self.device.create_descriptor_pool(&info, None) }?;
        self.pools.push((pool, SETS_PER_POOL));
        let i = self.pools.len() - 1;
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: the pool is new and has room.
        let set = unsafe { self.device.allocate_descriptor_sets(&info) }?[0];
        self.pools[i].1 -= 1;
        Ok((set, i))
    }

    /// `createTexture`: the image, its view and descriptor set.
    fn create_texture(&mut self, tex: &Texture) -> Result<GpuTexture, vk::Result> {
        let (width, height) = (tex.width(), tex.height());
        let format = texture_format(tex.kind(), self.rgba_upload);
        let d = &self.device;
        let mut t = GpuTexture {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            set: vk::DescriptorSet::null(),
            pool: 0,
            smooth_set: vk::DescriptorSet::null(),
            smooth_pool: 0,
            width,
            height,
        };
        // SAFETY: valid create infos on a live device; on errors the
        // objects created so far are destroyed below.
        let created = unsafe {
            (|| {
                let info = vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(format)
                    .extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .initial_layout(vk::ImageLayout::UNDEFINED);
                t.image = d.create_image(&info, None)?;
                let req = d.get_image_memory_requirements(t.image);
                let type_index = find_memory_type(
                    &self.memory,
                    req.memory_type_bits,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                )
                .or_else(|| {
                    find_memory_type(
                        &self.memory,
                        req.memory_type_bits,
                        vk::MemoryPropertyFlags::empty(),
                    )
                })
                .ok_or(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)?;
                t.memory = d.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_index),
                    None,
                )?;
                d.bind_image_memory(t.image, t.memory, 0)?;
                t.view = d.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(t.image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(color_range()),
                    None,
                )?;
                Ok::<(), vk::Result>(())
            })()
        };
        let created = created.and_then(|()| {
            let (set, pool) = self.allocate_set()?;
            t.set = set;
            t.pool = pool;
            Ok(())
        });
        if let Err(e) = created {
            // SAFETY: the objects are unused; null handles are ignored.
            unsafe {
                self.device.destroy_image_view(t.view, None);
                self.device.destroy_image(t.image, None);
                self.device.free_memory(t.memory, None);
            }
            return Err(e);
        }
        self.write_set(
            t.set,
            t.view,
            sampler_index(tex.linear(), tex.repeat(), false),
        );
        Ok(t)
    }

    /// Points the descriptor set `set` at the image view `view` and the
    /// sampler `sampler` (a [`sampler_index`]).
    fn write_set(&self, set: vk::DescriptorSet, view: vk::ImageView, sampler: usize) {
        let image_info = [vk::DescriptorImageInfo::default()
            .sampler(self.samplers[sampler])
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info);
        // SAFETY: the set is not in use by any command buffer yet.
        unsafe { self.device.update_descriptor_sets(&[write], &[]) };
    }

    /// The descriptor set drawing the texture in `slot` with ES's filters,
    /// or Batocera's `GL_LINEAR` both ways (`smooth`: its second set, made
    /// on its first such draw; `None` if that fails).
    fn texture_set(&mut self, slot: u32, smooth: bool, repeat: bool) -> Option<vk::DescriptorSet> {
        let t = self.textures[slot as usize].as_ref()?;
        if !smooth {
            return Some(t.set);
        }
        if t.smooth_set != vk::DescriptorSet::null() {
            return Some(t.smooth_set);
        }
        let view = t.view;
        let (set, pool) = match self.allocate_set() {
            Ok(s) => s,
            Err(e) => {
                error!("Vulkan: descriptor set allocation failed: {e}");
                return None;
            }
        };
        self.write_set(set, view, sampler_index(true, repeat, true));
        let t = self.textures[slot as usize].as_mut()?;
        t.smooth_set = set;
        t.smooth_pool = pool;
        Some(set)
    }

    /// The descriptor set to draw `cmds[cmd]`'s texture with, creating the
    /// texture or queueing its upload (at `*staging` in the staging buffer)
    /// when needed. `None`: the texture can't be drawn.
    fn prepare_texture(
        &mut self,
        cmds: &[ListCmd],
        cmd: usize,
        staging: &mut u64,
    ) -> Option<vk::DescriptorSet> {
        let tex = cmds[cmd].texture.as_deref()?;
        let smooth = cmds[cmd].smooth;
        let (slot, update) = match self.slot_of(tex) {
            Some((_, s)) if s.index == INVALID_SLOT => return None,
            Some((version, s)) => {
                let set = self.texture_set(s.index, smooth, tex.repeat());
                if version == tex.version() {
                    return set;
                }
                // Glyphs were added to the atlas: refresh the texels
                // changed since the last upload (`updateTexture`).
                if tex.is_released() {
                    // each update kept since the texels were released
                    tex.set_gpu_handle(Some(Box::new(VkTexture(s.clone()))));
                    for (r, piece) in tex.take_pending() {
                        self.queue_upload((cmd, tex.kind()), s.index, r, Some(piece), staging);
                    }
                    return set;
                }
                let region = tex.dirty_rect();
                tex.set_gpu_handle(Some(Box::new(VkTexture(s.clone()))));
                if region.is_empty() {
                    return set;
                }
                (s.index, Some(region))
            }
            None => {
                let (w, h) = (tex.width(), tex.height());
                let index = if w == 0 || h == 0 || w.max(h) > self.max_image_dimension {
                    error!(
                        "Vulkan: can't create a {w}x{h} texture (limit {})",
                        self.max_image_dimension
                    );
                    INVALID_SLOT
                } else {
                    match self.create_texture(tex) {
                        Ok(t) => {
                            let index = match self.free_slots.pop() {
                                Some(i) => i,
                                None => {
                                    self.textures.push(None);
                                    (self.textures.len() - 1) as u32
                                }
                            };
                            self.textures[index as usize] = Some(t);
                            index
                        }
                        Err(e) => {
                            // Retried next frame (memory may be freed).
                            error!("Vulkan: texture creation failed: {e}");
                            return None;
                        }
                    }
                };
                tex.set_gpu_handle(Some(Box::new(VkTexture(Rc::new(Slot {
                    index,
                    painter: self.id,
                    graveyard: self.graveyard.clone(),
                })))));
                if index == INVALID_SLOT {
                    return None;
                }
                (index, None)
            }
        };
        let whole = Rect::new(0, 0, tex.width() as i32, tex.height() as i32);
        match update {
            Some(r) => self.queue_upload((cmd, tex.kind()), slot, r, None, staging),
            None => {
                let offset = staging.next_multiple_of(UPLOAD_ALIGN);
                *staging = offset + texel_bytes(tex.kind(), tex.width(), tex.height()) as u64;
                self.uploads.push(Upload {
                    cmd,
                    slot,
                    offset,
                    update: false,
                    region: whole,
                    piece: None,
                });
            }
        }
        self.texture_set(slot, smooth, tex.repeat())
    }

    /// Queues the refresh of `region` of `cmds[cmd]`'s texture in `slot`
    /// (at `*staging` in the staging buffer), from `piece` or the
    /// texture's texels.
    fn queue_upload(
        &mut self,
        (cmd, kind): (usize, TextureType),
        slot: u32,
        region: Rect,
        piece: Option<Pixels>,
        staging: &mut u64,
    ) {
        let offset = staging.next_multiple_of(UPLOAD_ALIGN);
        *staging = offset + texel_bytes(kind, region.w as u32, region.h as u32) as u64;
        self.uploads.push(Upload {
            cmd,
            slot,
            offset,
            update: true,
            region,
            piece,
        });
    }

    /// Copies the queued textures into the staging buffer and records
    /// their transfers. On failure the textures lose their handle, so the
    /// next frame starts over.
    fn record_uploads(
        &mut self,
        slot: usize,
        cb: vk::CommandBuffer,
        cmds: &[ListCmd],
        staging_size: u64,
    ) {
        if self.uploads.is_empty() {
            return;
        }
        let frame = &mut self.frames[slot];
        if let Err(e) = frame
            .staging
            .ensure(&self.device, &self.memory, staging_size)
        {
            error!("Vulkan: staging buffer allocation failed: {e}");
            for u in self.uploads.drain(..) {
                if let Some(t) = &cmds[u.cmd].texture {
                    t.set_gpu_handle(None);
                }
                let dead = self.textures[u.slot as usize]
                    .as_ref()
                    .map(|t| (t.set, t.smooth_set));
                for s in &mut self.sets {
                    if dead.is_some_and(|(set, smooth)| *s == set || *s == smooth) {
                        *s = vk::DescriptorSet::null();
                    }
                }
            }
            return;
        }
        for u in &self.uploads {
            let Some(tex) = cmds[u.cmd].texture.as_deref() else {
                continue;
            };
            let len = texel_bytes(tex.kind(), u.region.w as u32, u.region.h as u32);
            let dst = frame.staging.bytes(u.offset, len);
            match &u.piece {
                Some(piece) => {
                    let all = Rect::new(0, 0, u.region.w, u.region.h);
                    write_region(piece, u.region.w as u32, all, self.rgba_upload, dst);
                }
                None if u.update => {
                    write_region(&tex.pixels(), tex.width(), u.region, self.rgba_upload, dst);
                }
                None => {
                    write_region(
                        &tex.upload_source(),
                        tex.width(),
                        u.region,
                        self.rgba_upload,
                        dst,
                    );
                    // the GPU (the staging buffer, then the image) holds
                    // the texels: the RAM copy can go
                    tex.on_uploaded();
                }
            }
        }

        // Layout transitions: a new image's content is undefined (it is
        // rewritten whole); a refreshed one keeps its texels outside the
        // region, and may be sampled by the previous frame, still in
        // flight: wait for fragment shading.
        let mut src_stage = vk::PipelineStageFlags::TOP_OF_PIPE;
        self.barriers.clear();
        for u in &self.uploads {
            if u.update {
                src_stage = vk::PipelineStageFlags::FRAGMENT_SHADER;
            }
            let image = self.textures[u.slot as usize]
                .as_ref()
                .map_or(vk::Image::null(), |t| t.image);
            let old_layout = if u.update {
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            } else {
                vk::ImageLayout::UNDEFINED
            };
            self.barriers.push(
                vk::ImageMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::empty())
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(color_range()),
            );
        }
        let d = &self.device;
        // SAFETY: the command buffer is recording; the images and the
        // staging buffer are live and large enough.
        unsafe {
            d.cmd_pipeline_barrier(
                cb,
                src_stage,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &self.barriers,
            );
            for u in &self.uploads {
                let Some(t) = self.textures[u.slot as usize].as_ref() else {
                    continue;
                };
                let r = u.region;
                debug_assert!(r.x + r.w <= t.width as i32 && r.y + r.h <= t.height as i32);
                let region = vk::BufferImageCopy::default()
                    .buffer_offset(u.offset)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_offset(vk::Offset3D {
                        x: r.x,
                        y: r.y,
                        z: 0,
                    })
                    .image_extent(vk::Extent3D {
                        width: r.w as u32,
                        height: r.h as u32,
                        depth: 1,
                    });
                d.cmd_copy_buffer_to_image(
                    cb,
                    frame.staging.buffer,
                    t.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
            for b in &mut self.barriers {
                *b = b
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            }
            d.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &self.barriers,
            );
        }
        self.uploads.clear();
    }

    /// Records the frame: texture uploads, then the render pass clearing
    /// `framebuffer` (of size `extent`) and drawing `list` placed by
    /// `geometry`. The command buffer is left open for the caller.
    pub fn record(
        &mut self,
        slot: usize,
        list: &DisplayList,
        framebuffer: vk::Framebuffer,
        extent: vk::Extent2D,
        geometry: &Geometry,
    ) -> Result<vk::CommandBuffer, String> {
        self.record_in(slot, list, self.render_pass, framebuffer, extent, geometry)
    }

    /// [`record`](Self::record) with `render_pass`, a render pass
    /// compatible with the painter's.
    fn record_in(
        &mut self,
        slot: usize,
        list: &DisplayList,
        render_pass: vk::RenderPass,
        framebuffer: vk::Framebuffer,
        extent: vk::Extent2D,
        geometry: &Geometry,
    ) -> Result<vk::CommandBuffer, String> {
        let cb = self.frames[slot].cmd;
        let pool = self.frames[slot].pool;
        // SAFETY: the slot's fence was waited for: the GPU is done with
        // its command buffer.
        unsafe {
            self.device
                .reset_command_pool(pool, vk::CommandPoolResetFlags::empty())
                .and_then(|()| {
                    self.device.begin_command_buffer(
                        cb,
                        &vk::CommandBufferBeginInfo::default()
                            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                    )
                })
                .map_err(|e| format!("vkBeginCommandBuffer failed: {e}"))?;
        }

        build_batches(list, &mut self.verts, &mut self.batches);
        let cmds = list.cmds();
        let bytes = super::vertex_bytes(&self.verts);
        if !bytes.is_empty() {
            let frame = &mut self.frames[slot];
            if let Err(e) = frame
                .vertices
                .ensure(&self.device, &self.memory, bytes.len() as u64)
            {
                error!("Vulkan: vertex buffer allocation failed: {e}");
                self.batches.clear();
            } else {
                frame.vertices.bytes(0, bytes.len()).copy_from_slice(bytes);
            }
        }

        // Textures first: transfers can't be recorded inside a render pass.
        self.sets.clear();
        let mut staging = 0;
        for i in 0..self.batches.len() {
            let cmd = self.batches[i].cmd;
            let set = if cmds[cmd].texture.is_some() {
                self.prepare_texture(cmds, cmd, &mut staging)
                    .unwrap_or(vk::DescriptorSet::null())
            } else {
                vk::DescriptorSet::null()
            };
            self.sets.push(set);
        }
        self.record_uploads(slot, cb, cmds, staging);

        let clear = [vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 1.0],
            },
        }];
        let full = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        };
        // SAFETY: the command buffer is recording; the framebuffer was
        // created for a render pass compatible with ours.
        unsafe {
            self.device.cmd_begin_render_pass(
                cb,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(render_pass)
                    .framebuffer(framebuffer)
                    .render_area(full)
                    .clear_values(&clear),
                vk::SubpassContents::INLINE,
            );
        }
        if !self.batches.is_empty() {
            self.draw_batches(slot, cb, cmds, extent, geometry);
        }
        // SAFETY: the render pass was begun above.
        unsafe { self.device.cmd_end_render_pass(cb) };
        Ok(cb)
    }

    fn draw_batches(
        &mut self,
        slot: usize,
        cb: vk::CommandBuffer,
        cmds: &[ListCmd],
        extent: vk::Extent2D,
        geometry: &Geometry,
    ) {
        let vp = viewport(geometry);
        let mvp = projection(geometry);
        // SAFETY: recording inside the render pass; the vertex buffer holds
        // every batch's vertices.
        unsafe {
            self.device.cmd_set_viewport(
                cb,
                0,
                &[vk::Viewport {
                    x: vp.x as f32,
                    y: vp.y as f32,
                    width: vp.w as f32,
                    height: vp.h as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            self.device.cmd_push_constants(
                cb,
                self.layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                super::floats_as_bytes(&mvp),
            );
            self.device
                .cmd_bind_vertex_buffers(cb, 0, &[self.frames[slot].vertices.buffer], &[0]);
        }
        let mut bound = Bound::default();
        for i in 0..self.batches.len() {
            let batch = self.batches[i];
            let cmd = &cmds[batch.cmd];
            let set = self.sets[i];
            if cmd.texture.is_some() && set == vk::DescriptorSet::null() {
                continue;
            }
            let Some(sc) = scissor_rect(cmd.clip, geometry, extent) else {
                continue;
            };
            let key = PipelineKey {
                shader: shader_for(cmd),
                prim: batch.mode,
                src: cmd.src,
                dst: cmd.dst,
            };
            let pipeline = match self.pipeline(key) {
                Ok(p) => p,
                Err(e) => {
                    warn!("Vulkan: pipeline creation failed for {key:?}: {e}");
                    continue;
                }
            };
            let d = &self.device;
            // SAFETY: recording inside the render pass; the set and the
            // pipeline are live; the range lies within the vertex buffer.
            unsafe {
                if bound.pipeline != Some(pipeline) {
                    d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline);
                    bound.pipeline = Some(pipeline);
                }
                if set != vk::DescriptorSet::null() && bound.set != Some(set) {
                    d.cmd_bind_descriptor_sets(
                        cb,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.layout,
                        0,
                        &[set],
                        &[],
                    );
                    bound.set = Some(set);
                }
                if bound.scissor != Some(sc) {
                    d.cmd_set_scissor(
                        cb,
                        0,
                        &[vk::Rect2D {
                            offset: vk::Offset2D { x: sc.x, y: sc.y },
                            extent: vk::Extent2D {
                                width: sc.w as u32,
                                height: sc.h as u32,
                            },
                        }],
                    );
                    bound.scissor = Some(sc);
                }
                d.cmd_draw(cb, batch.count as u32, 1, batch.first as u32, 0);
            }
        }
    }

    /// Ends the command buffer and submits it, waiting for `wait` (at the
    /// color output stage) and signaling `signal`.
    pub fn submit(
        &mut self,
        slot: usize,
        wait: Option<vk::Semaphore>,
        signal: Option<vk::Semaphore>,
    ) -> Result<(), String> {
        let f = &self.frames[slot];
        let wait_sems = wait.as_slice();
        let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let signal_sems = signal.as_slice();
        let cbs = [f.cmd];
        let info = vk::SubmitInfo::default()
            .wait_semaphores(wait_sems)
            .wait_dst_stage_mask(&stages[..wait_sems.len()])
            .command_buffers(&cbs)
            .signal_semaphores(signal_sems);
        // SAFETY: the command buffer is recording and its resources are
        // live; the fence was waited for by `begin_frame`.
        unsafe {
            self.device
                .end_command_buffer(f.cmd)
                .map_err(|e| format!("vkEndCommandBuffer failed: {e}"))?;
            self.device
                .reset_fences(&[f.fence])
                .map_err(|e| format!("vkResetFences failed: {e}"))?;
            self.device
                .queue_submit(self.queue, &[info], f.fence)
                .map_err(|e| format!("vkQueueSubmit failed: {e}"))?;
        }
        self.frame += 1;
        Ok(())
    }

    /// Records the screen effects (batocera themes' `screenshader`
    /// elements) over the frame just recorded into `cb`: `target` is the
    /// image of `framebuffer`, drawn for `geometry` (see
    /// [`effects`](super::effects)). The effects' objects are created on
    /// first use; when that fails the frames are shown without effects.
    #[allow(clippy::too_many_arguments)]
    pub fn record_screen_effects(
        &mut self,
        cb: vk::CommandBuffer,
        target: vk::Image,
        framebuffer: vk::Framebuffer,
        extent: vk::Extent2D,
        geometry: &Geometry,
        effects: &[ScreenEffectRegion],
    ) {
        if effects.is_empty() || self.effects_failed {
            return;
        }
        if self.effects.is_none() {
            match EffectPass::new(&self.device, self.memory, self.format, self.final_layout) {
                Ok(pass) => self.effects = Some(pass),
                Err(e) => {
                    error!("Vulkan: screen effects unavailable: {e}");
                    self.effects_failed = true;
                    return;
                }
            }
        }
        let Some(pass) = self.effects.as_mut() else {
            return;
        };
        if let Err(e) = pass.record(cb, target, framebuffer, extent, geometry, effects) {
            error!("Vulkan: screen effects unavailable: {e}");
            self.effects_failed = true;
        }
    }

    /// Destroys the screen effects' objects (no effect on display anymore),
    /// once the GPU is done with them.
    pub fn drop_screen_effects(&mut self) {
        if self.effects.is_some() {
            // SAFETY: plain wait on a live device.
            unsafe {
                let _ = self.device.device_wait_idle();
            }
            self.effects = None;
        }
    }

    /// Whether the screen effects' objects exist, and the bytes of their
    /// copy image (tests).
    #[cfg(test)]
    pub fn screen_effects_state(&self) -> (bool, u64) {
        self.effects
            .as_ref()
            .map_or((false, 0), |p| (true, p.copy_bytes()))
    }

    /// Draws `list` for the screen of `geometry` into an offscreen image of
    /// the screen's size, unrotated, and calls `f` with its pixels
    /// (`0xFFRRGGBB`, top-down rows, width, height). Returns `Ok(false)`
    /// when the image format can't be read back. The image, the buffer and
    /// the render pass are destroyed before returning: a one-off, waited
    /// for.
    pub fn capture(
        &mut self,
        list: &DisplayList,
        geometry: &Geometry,
        f: &mut dyn FnMut(&[u32], i32, i32),
    ) -> Result<bool, String> {
        let Some(rgb) = effects::rgb_bytes(self.format) else {
            return Ok(false);
        };
        let g = effects::capture_geometry(geometry);
        let (w, h) = (g.screen_width.max(0) as u32, g.screen_height.max(0) as u32);
        if w == 0 || h == 0 || w.max(h) > self.max_image_dimension {
            return Ok(false);
        }
        let d = self.device.clone();
        let size = u64::from(w) * u64::from(h) * 4;
        let mut image = ImageBox::default();
        let mut buffer = ReadbackBuffer {
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
        };
        let mut pass = vk::RenderPass::null();
        let mut framebuffer = vk::Framebuffer::null();
        let mut run = || -> Result<bool, String> {
            let err = |e: vk::Result| format!("capture: {e}");
            image = ImageBox::new(
                &d,
                &self.memory,
                self.format,
                (w, h),
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            )
            .map_err(err)?;
            buffer = ReadbackBuffer::new(&d, &self.memory, size).map_err(err)?;
            // the image stays a color attachment (no transition ordered by
            // the painter's outgoing dependency): `record_readback` moves it
            pass = create_render_pass(
                &d,
                self.format,
                false,
                (
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                ),
                self.final_layout,
            )
            .map_err(err)?;
            let attachments = [image.view];
            // SAFETY: valid create info on a live device.
            framebuffer = unsafe {
                d.create_framebuffer(
                    &vk::FramebufferCreateInfo::default()
                        .render_pass(pass)
                        .attachments(&attachments)
                        .width(w)
                        .height(h)
                        .layers(1),
                    None,
                )
            }
            .map_err(err)?;
            let slot = self.begin_frame()?;
            let extent = vk::Extent2D {
                width: w,
                height: h,
            };
            let cb = self.record_in(slot, list, pass, framebuffer, extent, &g)?;
            record_readback(&d, cb, image.image, buffer.buffer, (w, h));
            self.submit(slot, None, None)?;
            let fence = self.frames[slot].fence;
            // SAFETY: the fence belongs to this device; once signaled the
            // copy is complete and visible to the host (barrier recorded
            // by `record_readback`); the memory is host-visible and
            // coherent, `size` bytes long.
            unsafe {
                d.wait_for_fences(&[fence], true, u64::MAX).map_err(err)?;
                let ptr = d
                    .map_memory(buffer.memory, 0, size, vk::MemoryMapFlags::empty())
                    .map_err(err)?
                    .cast::<u8>();
                let bytes = std::slice::from_raw_parts(ptr, size as usize);
                let frame: Vec<u32> = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| {
                        0xFF00_0000
                            | u32::from(p[rgb[0]]) << 16
                            | u32::from(p[rgb[1]]) << 8
                            | u32::from(p[rgb[2]])
                    })
                    .collect();
                d.unmap_memory(buffer.memory);
                f(&frame, w as i32, h as i32);
            }
            Ok(true)
        };
        let result = run();
        // SAFETY: once the device is idle nothing uses the objects; null
        // handles are ignored.
        unsafe {
            let _ = d.device_wait_idle();
            d.destroy_framebuffer(framebuffer, None);
            d.destroy_render_pass(pass, None);
        }
        buffer.destroy(&d);
        image.destroy(&d);
        result
    }

    /// Waits for every submitted frame (tests read results back).
    #[cfg(test)]
    pub fn wait_idle(&self) {
        let fences: Vec<vk::Fence> = self.frames.iter().map(|f| f.fence).collect();
        // SAFETY: the fences belong to this device.
        let _ = unsafe { self.device.wait_for_fences(&fences, true, u64::MAX) };
    }

    /// Number of live GPU textures (tests).
    #[cfg(test)]
    pub fn live_textures(&self) -> usize {
        self.textures.iter().filter(|t| t.is_some()).count()
    }

    /// Number of pipelines created (tests).
    #[cfg(test)]
    pub fn pipeline_count(&self) -> usize {
        self.pipelines.len()
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        let d = &self.device;
        // SAFETY: waiting for the device makes every object unused; null
        // handles (partially built painter) are ignored.
        unsafe {
            let _ = d.device_wait_idle();
            self.effects = None;
            for t in self.textures.drain(..).flatten() {
                d.destroy_image_view(t.view, None);
                d.destroy_image(t.image, None);
                d.free_memory(t.memory, None);
            }
            for (pool, _) in self.pools.drain(..) {
                d.destroy_descriptor_pool(pool, None);
            }
            for (_, p) in self.pipelines.drain(..) {
                d.destroy_pipeline(p, None);
            }
            for f in &mut self.frames {
                f.vertices.release(d);
                f.staging.release(d);
                d.destroy_fence(f.fence, None);
                d.destroy_command_pool(f.pool, None);
            }
            for s in self.samplers {
                d.destroy_sampler(s, None);
            }
            for m in self.modules {
                d.destroy_shader_module(m, None);
            }
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_render_pass(self.render_pass, None);
        }
        // Handles still held by live textures now point to a dead painter:
        // they are recognized by its id and recreated by the next one.
    }
}

fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}

/// Writes a texture's texels in the layout of its image format.
#[cfg(test)]
pub(super) fn write_texels(pixels: &Pixels, upload: RgbaUpload, dst: &mut [u8]) {
    let n = match pixels {
        Pixels::Alpha(p) => p.len(),
        Pixels::Rgba(p) => p.len(),
    } as u32;
    write_region(pixels, n, Rect::new(0, 0, n as i32, 1), upload, dst);
}

/// Writes the texels of `region` of a `width` texels wide texture, tightly
/// packed, in the layout of its image format.
pub(super) fn write_region(
    pixels: &Pixels,
    width: u32,
    region: Rect,
    upload: RgbaUpload,
    dst: &mut [u8],
) {
    let (w, x, y) = (width as usize, region.x as usize, region.y as usize);
    let rw = region.w as usize;
    match pixels {
        Pixels::Alpha(p) => {
            for (d, row) in dst.chunks_exact_mut(rw).zip(p[y * w..].chunks(w)) {
                d.copy_from_slice(&row[x..x + rw]);
            }
        }
        Pixels::Rgba(p) => {
            for (d, row) in dst.chunks_exact_mut(rw * 4).zip(p[y * w..].chunks(w)) {
                let row = &row[x..x + rw];
                match upload {
                    // `0xAARRGGBB` words are `b, g, r, a` bytes on
                    // little-endian.
                    RgbaUpload::Bgra => d.copy_from_slice(super::words_as_bytes(row)),
                    RgbaUpload::Convert => {
                        for (d, &t) in d.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                            d.copy_from_slice(&[
                                (t >> 16) as u8,
                                (t >> 8) as u8,
                                t as u8,
                                (t >> 24) as u8,
                            ]);
                        }
                    }
                }
            }
        }
    }
}
