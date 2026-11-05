//! `backend::vulkan`: Vulkan 1.0 renderer backend through SDL2. Not an ES
//! file and not part of ES: ES only has OpenGL renderers. It draws the same
//! display list as [`super::gl`] with the same semantics, so the pixels
//! match the GL and software backends:
//!
//! * the projection, viewport and scissor follow `Renderer::init` /
//!   `setScissor` for `ScreenRotate` and `ScreenOffsetX/Y` (Vulkan's
//!   framebuffer origin is the top-left corner, so window coordinates are
//!   used as they are and only the clip-space Y axis is flipped);
//! * the shaders are `Renderer_GLES20`'s, in GLSL 4.50 compiled to SPIR-V
//!   (`vulkan/shaders`, `scripts/build-shaders.sh`): RGBA textures, alpha
//!   textures (one byte per texel, `R8` images read as alpha) and untextured
//!   draws;
//! * blending is `glBlendFunc`'s: Vulkan 1.0 bakes it into pipelines, so
//!   there is one pipeline per (shader, primitive, blend pair), the usual
//!   ones created up front and others on first use; the framebuffer's
//!   alpha is never written and stays 1, as the software backend assumes;
//! * samplers: magnification nearest, minification linear when the
//!   texture is `linear`, repeat or clamp to edge, no mipmaps, like ES's
//!   `glTexParameteri` calls.
//!
//! As in the GL backend, consecutive commands with the same state are
//! drawn by one `vkCmdDraw` (strips joined by degenerate triangles), the
//! frame's vertices go to one buffer (one per frame in flight, grown on
//! demand and reused), and textures are uploaded lazily, the first time a
//! command uses them, and refreshed when
//! [`Texture::version`](crate::core::renderer::Texture::version) changes.
//! Dropping a texture queues its GPU objects, destroyed once no frame
//! in flight can use them. Two frames are in flight.

mod context;
mod painter;
mod swapchain;
#[cfg(test)]
mod tests;

use ash::vk;
use ash::vk::Handle;
use log::{error, info};

use super::sdl::{SdlDisplay, screen_rect_to_window};
use context::{DeviceBox, InstanceBox, SurfaceQuery};
use painter::{FRAMES_IN_FLIGHT, Painter};
use swapchain::{
    SurfaceBox, Swapchain, SwapchainParams, choose_present_mode, choose_surface_format,
};

use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, Geometry, ListCmd, Primitive, Rect, Swap, TextureType,
    Vertex, same_texture,
};

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// `Renderer::convertColor`: ES `0xRRGGBBAA` to the bytes `r, g, b, a`
/// read by the `R8G8B8A8_UNORM` vertex attribute.
pub fn convert_color(color: u32) -> [u8; 4] {
    color.to_be_bytes()
}

/// `convertBlendFactor`.
pub fn convert_blend_factor(factor: Blend) -> vk::BlendFactor {
    match factor {
        Blend::Zero => vk::BlendFactor::ZERO,
        Blend::One => vk::BlendFactor::ONE,
        Blend::SrcColor => vk::BlendFactor::SRC_COLOR,
        Blend::OneMinusSrcColor => vk::BlendFactor::ONE_MINUS_SRC_COLOR,
        Blend::SrcAlpha => vk::BlendFactor::SRC_ALPHA,
        Blend::OneMinusSrcAlpha => vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        Blend::DstColor => vk::BlendFactor::DST_COLOR,
        Blend::OneMinusDstColor => vk::BlendFactor::ONE_MINUS_DST_COLOR,
        Blend::DstAlpha => vk::BlendFactor::DST_ALPHA,
        Blend::OneMinusDstAlpha => vk::BlendFactor::ONE_MINUS_DST_ALPHA,
    }
}

/// `Renderer::init`'s viewport for `ScreenRotate`, in window coordinates
/// (top-left origin, which is also Vulkan's framebuffer origin): the screen
/// area placed in the window.
pub fn viewport(g: &Geometry) -> Rect {
    screen_rect_to_window(Rect::new(0, 0, g.screen_width, g.screen_height), g)
}

/// `Renderer::init`'s projection (`orthoProjection` followed by the
/// `ScreenRotate` rotation and translation), column-major, for Vulkan's
/// clip space whose Y axis points down: GL's Y row negated. Display-list
/// vertices are already in screen space, so this is the whole MVP. Quarter
/// turns use exact coefficients.
pub fn projection(g: &Geometry) -> [f32; 16] {
    let sx = 2.0 / g.screen_width as f32;
    let sy = 2.0 / g.screen_height as f32;
    // GL: clip.x = a * x + b * y + tx ; clip.y = c * x + d * y + ty
    let (a, b, tx, c, d, ty) = match g.screen_rotate {
        1 => (0.0, -sy, 1.0, -sx, 0.0, 1.0),
        2 => (-sx, 0.0, 1.0, 0.0, sy, -1.0),
        3 => (0.0, sy, -1.0, sx, 0.0, -1.0),
        _ => (sx, 0.0, -1.0, 0.0, -sy, 1.0),
    };
    [
        a, -c, 0.0, 0.0, //
        b, -d, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        tx, -ty, 0.0, 1.0,
    ]
}

/// `setScissor` for a command's clip rectangle, in framebuffer pixels:
/// the whole framebuffer when the clip covers the screen (ES disables the
/// scissor test then), otherwise the clip rectangle placed in the window.
/// `None` when nothing of it is visible.
pub fn scissor_rect(clip: Rect, g: &Geometry, extent: vk::Extent2D) -> Option<Rect> {
    let fb = Rect::new(0, 0, extent.width as i32, extent.height as i32);
    let r = if clip.x <= 0
        && clip.y <= 0
        && clip.x + clip.w >= g.screen_width
        && clip.y + clip.h >= g.screen_height
    {
        fb
    } else {
        screen_rect_to_window(clip, g).intersect(&fb)
    };
    (!r.is_empty()).then_some(r)
}

/// ES's `Renderer::Vertex` as laid out in the vertex buffer: position,
/// texture coordinates, color bytes `r, g, b, a`. 20 bytes, no padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuVertex {
    pub pos: [f32; 2],
    pub tex: [f32; 2],
    pub col: [u8; 4],
}

impl From<&Vertex> for GpuVertex {
    fn from(v: &Vertex) -> Self {
        Self {
            pos: [v.pos.x, v.pos.y],
            tex: [v.tex.x, v.tex.y],
            col: convert_color(v.col),
        }
    }
}

fn vertex_bytes(verts: &[GpuVertex]) -> &[u8] {
    // SAFETY: `GpuVertex` is `repr(C)`, made of `f32`s and `u8`s with no
    // padding (asserted by a test), so every byte is initialized; `u8` has
    // no alignment requirement.
    unsafe { std::slice::from_raw_parts(verts.as_ptr().cast::<u8>(), std::mem::size_of_val(verts)) }
}

fn words_as_bytes(words: &[u32]) -> &[u8] {
    // SAFETY: any `u32` is 4 initialized bytes; `u8` has no alignment
    // requirement.
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), std::mem::size_of_val(words)) }
}

fn floats_as_bytes(floats: &[f32]) -> &[u8] {
    // SAFETY: any `f32` is 4 initialized bytes; `u8` has no alignment
    // requirement.
    unsafe {
        std::slice::from_raw_parts(floats.as_ptr().cast::<u8>(), std::mem::size_of_val(floats))
    }
}

/// One `vkCmdDraw` over `count` vertices from `first`, with the state of
/// `cmds[cmd]` (the first command of the batch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub mode: Primitive,
    pub first: usize,
    pub count: usize,
    pub cmd: usize,
}

/// Whether two commands can be drawn by the same `vkCmdDraw`.
fn same_state(a: &ListCmd, b: &ListCmd) -> bool {
    a.kind == b.kind
        && a.src == b.src
        && a.dst == b.dst
        && a.clip == b.clip
        && same_texture(a.texture.as_ref(), b.texture.as_ref())
}

/// Converts a frame's display list into one vertex array and the batches
/// drawing it, exactly like the GL backend. Commands that draw nothing
/// (strips of fewer than 3 vertices, lines of fewer than 2) are skipped;
/// an odd trailing line vertex is dropped, as a line list ignores it.
pub fn build_batches(list: &DisplayList, verts: &mut Vec<GpuVertex>, batches: &mut Vec<Batch>) {
    verts.clear();
    batches.clear();
    let cmds = list.cmds();
    for (i, (cmd, cmd_verts)) in list.iter().enumerate() {
        let (src, min) = match cmd.kind {
            Primitive::Lines => (&cmd_verts[..cmd_verts.len() & !1], 2),
            Primitive::TriangleStrip => (cmd_verts, 3),
        };
        if src.len() < min {
            continue;
        }
        let merge = batches
            .last()
            .is_some_and(|b| same_state(&cmds[b.cmd], cmd));
        if merge {
            if cmd.kind == Primitive::TriangleStrip {
                // Degenerate triangles joining the strips: repeat the last
                // vertex of the previous strip and the first of this one.
                if let Some(&last) = verts.last() {
                    verts.push(last);
                }
                verts.push(GpuVertex::from(&src[0]));
            }
        } else {
            batches.push(Batch {
                mode: cmd.kind,
                first: verts.len(),
                count: 0,
                cmd: i,
            });
        }
        verts.extend(src.iter().map(GpuVertex::from));
        if let Some(b) = batches.last_mut() {
            b.count = verts.len() - b.first;
        }
    }
}

/// Fragment shader variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shader {
    /// Untextured (`bindTexture(0)`).
    Color = 0,
    Rgba = 1,
    Alpha = 2,
}

/// The fragment shader drawing a command.
pub fn shader_for<V>(cmd: &DrawCmd<V>) -> Shader {
    match cmd.texture.as_ref().map(|t| t.kind()) {
        None => Shader::Color,
        Some(TextureType::Rgba) => Shader::Rgba,
        Some(TextureType::Alpha) => Shader::Alpha,
    }
}

/// What a graphics pipeline bakes in: the shader, the topology and the
/// blend factors (Vulkan 1.0 has no dynamic blend state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineKey {
    pub shader: Shader,
    pub prim: Primitive,
    pub src: Blend,
    pub dst: Blend,
}

/// How RGBA texels (`0xAARRGGBB` words) reach the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RgbaUpload {
    /// Little-endian words are `b, g, r, a` bytes: copied as they are into
    /// a `B8G8R8A8_UNORM` image.
    Bgra,
    /// Converted to `r, g, b, a` bytes for an `R8G8B8A8_UNORM` image.
    Convert,
}

impl RgbaUpload {
    pub fn choose(bgra_sampled: bool, little_endian: bool) -> Self {
        if bgra_sampled && little_endian {
            Self::Bgra
        } else {
            Self::Convert
        }
    }
}

/// The image format of a texture.
pub fn texture_format(kind: TextureType, upload: RgbaUpload) -> vk::Format {
    match (kind, upload) {
        (TextureType::Alpha, _) => vk::Format::R8_UNORM,
        (TextureType::Rgba, RgbaUpload::Bgra) => vk::Format::B8G8R8A8_UNORM,
        (TextureType::Rgba, RgbaUpload::Convert) => vk::Format::R8G8B8A8_UNORM,
    }
}

/// Bytes uploaded for a `w` x `h` texture.
pub fn texel_bytes(kind: TextureType, w: u32, h: u32) -> usize {
    let bpp = if kind == TextureType::Rgba { 4 } else { 1 };
    w as usize * h as usize * bpp
}

/// Index of the sampler for a texture's filtering and wrapping.
pub fn sampler_index(linear: bool, repeat: bool) -> usize {
    usize::from(linear) | (usize::from(repeat) << 1)
}

// ---------------------------------------------------------------------------
// Backend

/// The per frame-in-flight "swapchain image acquired" semaphores.
struct FrameSync {
    device: ash::Device,
    image_available: [vk::Semaphore; FRAMES_IN_FLIGHT],
}

impl FrameSync {
    fn new(device: &ash::Device) -> Result<Self, String> {
        let mut s = Self {
            device: device.clone(),
            image_available: [vk::Semaphore::null(); FRAMES_IN_FLIGHT],
        };
        for sem in &mut s.image_available {
            // SAFETY: valid create info on a live device.
            *sem = unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                .map_err(|e| format!("vkCreateSemaphore failed: {e}"))?;
        }
        Ok(s)
    }
}

impl Drop for FrameSync {
    fn drop(&mut self) {
        for &s in &self.image_available {
            // SAFETY: the owner waited for the device to be idle; null
            // handles are ignored.
            unsafe { self.device.destroy_semaphore(s, None) };
        }
    }
}

/// The Vulkan renderer: draws the display list into the SDL window.
pub struct VulkanBackend {
    // Drop order: GPU objects, swapchain, surface, device, instance, then
    // the window (`SDL_DestroyWindow`).
    sync: FrameSync,
    painter: Painter,
    swapchain: Option<Swapchain>,
    surface: SurfaceBox,
    device: DeviceBox,
    instance: InstanceBox,
    display: SdlDisplay,
    format: vk::SurfaceFormatKHR,
    present_mode: vk::PresentModeKHR,
    /// The swapchain must be recreated before the next frame.
    recreate: bool,
    /// What the last frame did ([`Backend::last_swap`]).
    last_swap: Swap,
    /// The window shows the last frame handed to the backend (false until
    /// one is presented, and after a frame that could not be).
    shown: bool,
}

impl VulkanBackend {
    /// Instance, window surface, device, swapchain and pipelines for the
    /// SDL window (created with `SDL_WINDOW_VULKAN`), then the first black
    /// frame as `Renderer::init` presents. Validation layers are enabled in
    /// debug builds when installed.
    pub fn new(mut display: SdlDisplay, vsync: bool) -> Result<Self, String> {
        let proc = display.video.vulkan_get_proc_address_function()?;
        if proc.is_null() {
            return Err("SDL_Vulkan_GetVkGetInstanceProcAddr returned NULL".into());
        }
        // SAFETY: SDL returns the loader's `vkGetInstanceProcAddr`, whose
        // signature is `PFN_vkGetInstanceProcAddr`.
        let entry = unsafe {
            ash::Entry::from_static_fn(ash::StaticFn {
                get_instance_proc_addr: std::mem::transmute::<
                    *const (),
                    vk::PFN_vkGetInstanceProcAddr,
                >(proc),
            })
        };
        let extensions = display.window.vulkan_instance_extensions()?;
        let instance = InstanceBox::new(entry, &extensions, cfg!(debug_assertions))?;
        let raw = display
            .window
            .vulkan_create_surface(instance.instance.handle().as_raw() as usize)
            .map_err(|e| format!("SDL_Vulkan_CreateSurface failed: {e}"))?;
        let surface = SurfaceBox {
            loader: ash::khr::surface::Instance::new(&instance.entry, &instance.instance),
            surface: vk::SurfaceKHR::from_raw(raw),
        };
        let device = DeviceBox::new(
            &instance.instance,
            Some(&SurfaceQuery {
                loader: &surface.loader,
                surface: surface.surface,
            }),
            None,
        )?;
        // SAFETY: the surface and the physical device belong to the
        // instance.
        let (formats, modes) = unsafe {
            (
                surface
                    .loader
                    .get_physical_device_surface_formats(device.physical, surface.surface)
                    .map_err(|e| format!("vkGetPhysicalDeviceSurfaceFormatsKHR failed: {e}"))?,
                surface
                    .loader
                    .get_physical_device_surface_present_modes(device.physical, surface.surface)
                    .unwrap_or_default(),
            )
        };
        let format = choose_surface_format(&formats).ok_or("no Vulkan surface format")?;
        let present_mode = choose_present_mode(vsync, &modes);
        info!("Vulkan swapchain: {:?}, {present_mode:?}", format.format);
        let painter = Painter::new(&device, format.format, vk::ImageLayout::PRESENT_SRC_KHR)?;
        let sync = FrameSync::new(&device.device)?;

        display.set_icon();

        let mut backend = Self {
            sync,
            painter,
            swapchain: None,
            surface,
            device,
            instance,
            display,
            format,
            present_mode,
            recreate: true,
            last_swap: Swap::Unchanged,
            shown: false,
        };
        backend.recreate_swapchain()?;
        // Renderer::init ends with swapBuffers(): present a black frame.
        backend.render(&[], true);
        Ok(backend)
    }

    /// (Re)creates the swapchain for the window's current size.
    fn recreate_swapchain(&mut self) -> Result<(), String> {
        // SAFETY: plain wait on a live device.
        unsafe {
            let _ = self.device.device.device_wait_idle();
        }
        let old = self.swapchain.take();
        let (w, h) = self.display.window.vulkan_drawable_size();
        let params = SwapchainParams {
            instance: &self.instance.instance,
            device: &self.device,
            surface: &self.surface,
            format: self.format,
            present_mode: self.present_mode,
            render_pass: self.painter.render_pass,
            drawable: (w, h),
        };
        let new = Swapchain::new(
            &params,
            old.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.handle),
        );
        drop(old);
        self.swapchain = new?;
        self.recreate = self.swapchain.is_none();
        Ok(())
    }

    /// The window was resized under a surface that doesn't report its size
    /// (Wayland): the swapchain must follow the drawable size.
    fn window_resized(&self) -> bool {
        self.swapchain.as_ref().is_some_and(|s| {
            s.extent_from_window && {
                let (w, h) = self.display.window.vulkan_drawable_size();
                (w, h) != (s.extent.width, s.extent.height)
            }
        })
    }

    /// Acquires an image, draws the display list into it and presents it.
    /// Returns whether the image was queued for presentation.
    fn draw(&mut self, list: &DisplayList) -> Result<bool, String> {
        if self.recreate || self.swapchain.is_none() || self.window_resized() {
            self.recreate_swapchain()?;
        }
        let slot = self.painter.begin_frame()?;
        let acquired = self.sync.image_available[slot];
        let mut index = None;
        for _ in 0..2 {
            let Some(sc) = &self.swapchain else {
                // Minimized: nothing to draw into.
                return Ok(false);
            };
            // SAFETY: the swapchain and the semaphore are live; the
            // semaphore is unsignaled (its last wait completed with the
            // frame slot's fence).
            match unsafe {
                sc.loader()
                    .acquire_next_image(sc.handle, u64::MAX, acquired, vk::Fence::null())
            } {
                Ok((i, suboptimal)) => {
                    self.recreate |= suboptimal;
                    index = Some(i as usize);
                    break;
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.recreate_swapchain()?,
                Err(e) => return Err(format!("vkAcquireNextImageKHR failed: {e}")),
            }
        }
        let (Some(index), Some(sc)) = (index, &self.swapchain) else {
            return Ok(false);
        };
        let geometry = self.display.geometry;
        self.painter
            .record(slot, list, sc.framebuffers[index], sc.extent, &geometry)?;
        let done = sc.render_finished[index];
        self.painter.submit(slot, Some(acquired), Some(done))?;

        let waits = [done];
        let swapchains = [sc.handle];
        let indices = [index as u32];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&waits)
            .swapchains(&swapchains)
            .image_indices(&indices);
        // SAFETY: the image was acquired and its rendering submitted.
        match unsafe {
            sc.loader()
                .queue_present(self.device.present_queue, &present)
        } {
            Ok(suboptimal) => self.recreate |= suboptimal,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.recreate = true;
                return Ok(false);
            }
            Err(e) => return Err(format!("vkQueuePresentKHR failed: {e}")),
        }
        Ok(true)
    }
}

/// What presenting a frame in `mode` does: [`Swap::Synced`] when the
/// present mode waits for the vertical blank (FIFO), [`Swap::Presented`]
/// otherwise (`VSync` off: mailbox or immediate).
pub fn present_swap(mode: vk::PresentModeKHR) -> Swap {
    match mode {
        vk::PresentModeKHR::FIFO | vk::PresentModeKHR::FIFO_RELAXED => Swap::Synced,
        _ => Swap::Presented,
    }
}

impl Backend for VulkanBackend {
    /// Draws the frame and presents it (`swapBuffers`), repainting
    /// everything like the GL backends; but a frame drawing exactly what
    /// the window shows (the same display list as the previous frame,
    /// which was presented, nothing invalidated the window since: `force`,
    /// and the swapchain needs no recreation) is neither drawn nor
    /// presented: the presentation engine keeps showing the last image.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force && self.shown && !self.recreate && list == prev && !self.window_resized() {
            self.last_swap = Swap::Unchanged;
            return;
        }
        match self.draw(list) {
            Ok(presented) => {
                self.shown = presented;
                self.last_swap = if presented {
                    present_swap(self.present_mode)
                } else {
                    Swap::Unchanged
                };
            }
            Err(e) => {
                error!("Vulkan: {e}");
                self.shown = false;
                self.last_swap = Swap::Unchanged;
            }
        }
        #[cfg(feature = "perf-stats")]
        if self.shown {
            list.gpu_frame_stats(&self.display.geometry);
        }
    }

    fn last_swap(&self) -> Swap {
        self.last_swap
    }

    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        self.render_list(&DisplayList::from_cmds(cmds), &DisplayList::new(), true);
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        // The fields are destroyed after this, in declaration order, once
        // the GPU is done with them.
        // SAFETY: plain wait on a live device.
        unsafe {
            let _ = self.device.device.device_wait_idle();
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::{Texture, TextureRef};

    fn geometry(rotate: i32) -> Geometry {
        Geometry {
            window_width: 1000,
            window_height: 800,
            screen_width: 640,
            screen_height: 480,
            screen_offset_x: 10,
            screen_offset_y: 20,
            screen_rotate: rotate,
        }
    }

    fn vert(x: f32, y: f32) -> Vertex {
        Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), 0xFFFF_FFFF)
    }

    fn cmd(kind: Primitive, n: usize, texture: Option<TextureRef>, clip: Rect) -> DrawCmd {
        DrawCmd {
            kind,
            verts: (0..n).map(|i| vert(i as f32, 0.0)).collect(),
            texture,
            tex_version: 0,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip,
            bounds: clip,
        }
    }

    const EXTENT: vk::Extent2D = vk::Extent2D {
        width: 1000,
        height: 800,
    };

    #[test]
    fn color_conversion_matches_es() {
        // ES convertColor: 0xRRGGBBAA -> 0xAABBGGRR, read as bytes on a
        // little-endian machine.
        let c = 0x1122_3344;
        let es = {
            let (r, g, b, a) = (c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255);
            (a << 24) | (b << 16) | (g << 8) | r
        };
        assert_eq!(convert_color(c), es.to_le_bytes());
    }

    #[test]
    fn only_fifo_presents_pace_the_main_loop() {
        assert_eq!(present_swap(vk::PresentModeKHR::FIFO), Swap::Synced);
        assert_eq!(present_swap(vk::PresentModeKHR::FIFO_RELAXED), Swap::Synced);
        // VSync off (choose_present_mode): the main loop paces itself
        assert_eq!(present_swap(vk::PresentModeKHR::MAILBOX), Swap::Presented);
        assert_eq!(present_swap(vk::PresentModeKHR::IMMEDIATE), Swap::Presented);
    }

    #[test]
    fn blend_factors_map_to_vulkan() {
        assert_eq!(convert_blend_factor(Blend::Zero), vk::BlendFactor::ZERO);
        assert_eq!(convert_blend_factor(Blend::One), vk::BlendFactor::ONE);
        assert_eq!(
            convert_blend_factor(Blend::OneMinusDstColor),
            vk::BlendFactor::ONE_MINUS_DST_COLOR
        );
        assert_eq!(
            convert_blend_factor(Blend::OneMinusSrcAlpha),
            vk::BlendFactor::ONE_MINUS_SRC_ALPHA
        );
        assert_eq!(
            convert_blend_factor(Blend::DstAlpha),
            vk::BlendFactor::DST_ALPHA
        );
    }

    #[test]
    fn viewport_matches_renderer_init() {
        // Same rectangles as the GL backend's viewport, in top-left
        // window coordinates.
        assert_eq!(viewport(&geometry(0)), Rect::new(10, 20, 640, 480));
        assert_eq!(
            viewport(&geometry(1)),
            Rect::new(1000 - 20 - 480, 10, 480, 640)
        );
        assert_eq!(
            viewport(&geometry(2)),
            Rect::new(1000 - 10 - 640, 800 - 20 - 480, 640, 480)
        );
        assert_eq!(
            viewport(&geometry(3)),
            Rect::new(20, 800 - 10 - 640, 480, 640)
        );
    }

    /// Screen point -> framebuffer point through the MVP and the viewport,
    /// as the GPU does (Vulkan: `y_fb = vp.y + (1 + y_clip) / 2 * vp.h`).
    fn through_gpu(g: &Geometry, x: f32, y: f32) -> (f32, f32) {
        let m = projection(g);
        let cx = m[0] * x + m[4] * y + m[12];
        let cy = m[1] * x + m[5] * y + m[13];
        let vp = viewport(g);
        (
            vp.x as f32 + (cx + 1.0) / 2.0 * vp.w as f32,
            vp.y as f32 + (cy + 1.0) / 2.0 * vp.h as f32,
        )
    }

    #[test]
    fn projection_places_pixels_like_the_clip_transform() {
        for r in 0..4 {
            let g = geometry(r);
            for &(x, y) in &[(0, 0), (639, 0), (0, 479), (639, 479), (100, 200)] {
                let w = screen_rect_to_window(Rect::new(x, y, 1, 1), &g);
                let (wx, wy) = through_gpu(&g, x as f32 + 0.5, y as f32 + 0.5);
                assert!(
                    (wx - (w.x as f32 + 0.5)).abs() < 1e-3
                        && (wy - (w.y as f32 + 0.5)).abs() < 1e-3,
                    "rotate {r}: ({x},{y}) -> ({wx},{wy}), expected {w:?}"
                );
            }
        }
    }

    #[test]
    fn projection_keeps_depth_in_vulkan_range() {
        for r in 0..4 {
            let m = projection(&geometry(r));
            // z = 0 in, z_clip = 0 and w = 1 out: inside [0, w].
            assert_eq!((m[2], m[6], m[14]), (0.0, 0.0, 0.0));
            assert_eq!((m[3], m[7], m[15]), (0.0, 0.0, 1.0));
        }
    }

    #[test]
    fn scissor_covers_the_framebuffer_or_the_placed_clip() {
        let g = geometry(0);
        let full = Rect::new(0, 0, 1000, 800);
        assert_eq!(
            scissor_rect(Rect::new(0, 0, 640, 480), &g, EXTENT),
            Some(full)
        );
        assert_eq!(
            scissor_rect(Rect::new(-5, -5, 700, 500), &g, EXTENT),
            Some(full)
        );
        assert_eq!(
            scissor_rect(Rect::new(30, 40, 100, 50), &g, EXTENT),
            Some(Rect::new(40, 60, 100, 50))
        );
        for r in 0..4 {
            let g = geometry(r);
            let clip = Rect::new(30, 40, 100, 50);
            assert_eq!(
                scissor_rect(clip, &g, EXTENT),
                Some(screen_rect_to_window(clip, &g)),
                "rotate {r}"
            );
        }
        // Clamped to the framebuffer; nothing visible gives no scissor.
        let small = vk::Extent2D {
            width: 50,
            height: 70,
        };
        assert_eq!(
            scissor_rect(Rect::new(30, 40, 100, 50), &g, small),
            Some(Rect::new(40, 60, 10, 10))
        );
        assert_eq!(scissor_rect(Rect::new(300, 400, 10, 10), &g, small), None);
        assert_eq!(scissor_rect(Rect::new(30, 40, 0, 10), &g, EXTENT), None);
    }

    #[test]
    fn gpu_vertex_has_es_layout() {
        assert_eq!(std::mem::size_of::<GpuVertex>(), 20);
        let v = GpuVertex::from(&Vertex::new(
            Vec2::new(1.0, 2.0),
            Vec2::new(0.5, 0.25),
            0xAABB_CCDD,
        ));
        let bytes = vertex_bytes(std::slice::from_ref(&v));
        assert_eq!(&bytes[0..4], &1.0f32.to_ne_bytes());
        assert_eq!(&bytes[12..16], &0.25f32.to_ne_bytes());
        assert_eq!(&bytes[16..20], &[0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn consecutive_compatible_strips_share_one_draw() {
        let clip = Rect::new(0, 0, 640, 480);
        let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let cmds = vec![
            cmd(Primitive::TriangleStrip, 4, Some(tex.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(tex.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(tex), clip),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].count, 16);
        assert_eq!(verts[4], verts[3]);
        assert_eq!(verts[5], verts[6]);
    }

    #[test]
    fn state_changes_split_batches() {
        let clip = Rect::new(0, 0, 640, 480);
        let a = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let b = Texture::new(TextureType::Alpha, false, false, 1, 1, None);
        let mut inverted = cmd(Primitive::TriangleStrip, 4, None, clip);
        inverted.src = Blend::OneMinusDstColor;
        inverted.dst = Blend::Zero;
        let cmds = vec![
            cmd(Primitive::TriangleStrip, 4, Some(a.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(b), clip),
            cmd(Primitive::TriangleStrip, 4, Some(a), clip),
            cmd(Primitive::TriangleStrip, 4, None, clip),
            inverted,
            cmd(Primitive::TriangleStrip, 4, None, Rect::new(0, 0, 10, 10)),
            cmd(Primitive::Lines, 4, None, Rect::new(0, 0, 10, 10)),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(
            batches.iter().map(|b| b.cmd).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(verts.len(), 28);
        let shaders: Vec<Shader> = batches.iter().map(|b| shader_for(&cmds[b.cmd])).collect();
        assert_eq!(
            shaders,
            [
                Shader::Rgba,
                Shader::Alpha,
                Shader::Rgba,
                Shader::Color,
                Shader::Color,
                Shader::Color,
                Shader::Color
            ]
        );
    }

    #[test]
    fn lines_concatenate_and_drop_odd_vertices() {
        let clip = Rect::new(0, 0, 640, 480);
        let cmds = vec![
            cmd(Primitive::Lines, 3, None, clip),
            cmd(Primitive::Lines, 2, None, clip),
            cmd(Primitive::TriangleStrip, 2, None, clip),
            cmd(Primitive::Lines, 1, None, clip),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(
            batches,
            [Batch {
                mode: Primitive::Lines,
                first: 0,
                count: 4,
                cmd: 0
            }]
        );
    }

    #[test]
    fn pipeline_keys_distinguish_blend_pairs_and_primitives() {
        let k = |shader, prim, src, dst| PipelineKey {
            shader,
            prim,
            src,
            dst,
        };
        let base = k(
            Shader::Color,
            Primitive::TriangleStrip,
            Blend::SrcAlpha,
            Blend::OneMinusSrcAlpha,
        );
        assert_eq!(
            base,
            k(
                Shader::Color,
                Primitive::TriangleStrip,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha
            )
        );
        assert_ne!(
            base,
            k(
                Shader::Color,
                Primitive::TriangleStrip,
                Blend::OneMinusDstColor,
                Blend::Zero
            )
        );
        assert_ne!(
            base,
            k(
                Shader::Color,
                Primitive::Lines,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha
            )
        );
        assert_ne!(
            base,
            k(
                Shader::Alpha,
                Primitive::TriangleStrip,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha
            )
        );
    }

    #[test]
    fn texture_formats_and_sizes() {
        assert_eq!(RgbaUpload::choose(true, true), RgbaUpload::Bgra);
        assert_eq!(RgbaUpload::choose(false, true), RgbaUpload::Convert);
        assert_eq!(RgbaUpload::choose(true, false), RgbaUpload::Convert);
        assert_eq!(
            texture_format(TextureType::Alpha, RgbaUpload::Bgra),
            vk::Format::R8_UNORM
        );
        assert_eq!(
            texture_format(TextureType::Rgba, RgbaUpload::Bgra),
            vk::Format::B8G8R8A8_UNORM
        );
        assert_eq!(
            texture_format(TextureType::Rgba, RgbaUpload::Convert),
            vk::Format::R8G8B8A8_UNORM
        );
        assert_eq!(texel_bytes(TextureType::Rgba, 3, 2), 24);
        assert_eq!(texel_bytes(TextureType::Alpha, 3, 2), 6);
    }

    #[test]
    fn texels_are_written_in_the_image_layout() {
        use crate::core::renderer::Pixels;
        let rgba = Pixels::Rgba(vec![0x8011_2233, 0xFF00_00FF]);
        let mut out = [0u8; 8];
        painter::write_texels(&rgba, RgbaUpload::Convert, &mut out);
        assert_eq!(out, [0x11, 0x22, 0x33, 0x80, 0, 0, 0xFF, 0xFF]);
        painter::write_texels(&rgba, RgbaUpload::Bgra, &mut out);
        assert_eq!(&out[..4], &0x8011_2233u32.to_ne_bytes());
        let alpha = Pixels::Alpha(vec![1, 2, 3]);
        let mut out = [0u8; 3];
        painter::write_texels(&alpha, RgbaUpload::Bgra, &mut out);
        assert_eq!(out, [1, 2, 3]);
    }

    #[test]
    fn samplers_cover_filter_and_wrap_combinations() {
        let all: Vec<usize> = [(false, false), (true, false), (false, true), (true, true)]
            .iter()
            .map(|&(l, r)| sampler_index(l, r))
            .collect();
        assert_eq!(all, [0, 1, 2, 3]);
    }

    const SHADERS: [(&str, &[u8]); 4] = [
        ("es.vert", include_bytes!("vulkan/shaders/es.vert.spv")),
        (
            "es_color.frag",
            include_bytes!("vulkan/shaders/es_color.frag.spv"),
        ),
        (
            "es_rgba.frag",
            include_bytes!("vulkan/shaders/es_rgba.frag.spv"),
        ),
        (
            "es_alpha.frag",
            include_bytes!("vulkan/shaders/es_alpha.frag.spv"),
        ),
    ];

    fn words(spv: &[u8]) -> Vec<u32> {
        ash::util::read_spv(&mut std::io::Cursor::new(spv)).expect("SPIR-V words")
    }

    #[test]
    fn committed_spirv_is_vulkan_1_0() {
        for (name, spv) in SHADERS {
            let w = words(spv);
            assert_eq!(w[0], 0x0723_0203, "{name}: SPIR-V magic");
            // SPIR-V 1.0, the version Vulkan 1.0 consumes.
            assert_eq!(w[1], 0x0001_0000, "{name}: SPIR-V version");
        }
    }

    /// Recompiles the GLSL sources with glslc (when installed) and checks
    /// that the committed SPIR-V is up to date. The generator word (glslc's
    /// version) is ignored.
    #[test]
    fn committed_spirv_matches_sources() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/core/backend/vulkan/shaders");
        if std::process::Command::new("glslc")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: glslc not installed");
            return;
        }
        let tmp = tempfile::tempdir().expect("temp dir");
        for (name, spv) in SHADERS {
            let out = tmp.path().join(format!("{name}.spv"));
            let status = std::process::Command::new("glslc")
                .arg("--target-env=vulkan1.0")
                .arg("-o")
                .arg(&out)
                .arg(dir.join(name))
                .status()
                .expect("glslc runs");
            assert!(status.success(), "glslc failed on {name}");
            let mut fresh = words(&std::fs::read(&out).expect("compiled SPIR-V"));
            let mut committed = words(spv);
            fresh[2] = 0;
            committed[2] = 0;
            assert!(
                fresh == committed,
                "{name}.spv is stale: run scripts/build-shaders.sh"
            );
        }
    }
}
