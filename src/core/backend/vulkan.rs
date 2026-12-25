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
//!   `glTexParameteri` calls; with Batocera's rendering, linear both ways
//!   for the draws it filters (`DrawCmd::smooth`), through a second
//!   descriptor set made on the texture's first such draw.
//!
//! As in the GL backend, consecutive commands with the same state are
//! drawn by one `vkCmdDraw` (strips joined by degenerate triangles), the
//! frame's vertices go to one buffer (one per frame in flight, grown on
//! demand and reused), and textures are uploaded lazily, the first time a
//! command uses them, and refreshed when
//! [`Texture::version`](crate::core::renderer::Texture::version) changes.
//! Dropping a texture queues its GPU objects, destroyed once no frame
//! in flight can use them. Two frames are in flight.
//!
//! Batocera themes' screen effects (a copy of each region and a fragment
//! pass after the frame's render pass) and the frame read-back for the
//! menu background (an offscreen image the size of the screen) are in
//! [`effects`].

#![allow(unsafe_code)]

mod context;
mod effects;
mod painter;
mod swapchain;
#[cfg(test)]
mod tests;

use ash::vk;
use ash::vk::Handle;
use log::{error, info};

use super::gpu::{Batch, GpuVertex, build_batches, vertex_bytes, words_as_bytes};
use super::sdl::SdlDisplay;
use context::{DeviceBox, InstanceBox, SurfaceQuery};
use painter::{FRAMES_IN_FLIGHT, Painter};
use swapchain::{
    SurfaceBox, Swapchain, SwapchainParams, changed_surface_format, choose_present_mode,
    choose_surface_format,
};

use crate::core::renderer::effects::ScreenEffectRegion;
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, Geometry, Primitive, Rect, Swap, TextureType,
};

// ---------------------------------------------------------------------------
// Pure helpers (unit tested; the vertex layout and the batching shared with
// the GL backends are in `super::gpu`)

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
    g.screen_rect_to_window(Rect::new(0, 0, g.screen_width, g.screen_height))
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
        g.screen_rect_to_window(clip).intersect(&fb)
    };
    (!r.is_empty()).then_some(r)
}

fn floats_as_bytes(floats: &[f32]) -> &[u8] {
    bytemuck::cast_slice(floats)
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

/// Index of the sampler for a texture's filtering and wrapping: ES's
/// filters (`linear` minification), or Batocera's `GL_LINEAR` both ways
/// (`smooth`).
pub fn sampler_index(linear: bool, repeat: bool, smooth: bool) -> usize {
    if smooth {
        4 | usize::from(repeat)
    } else {
        usize::from(linear) | (usize::from(repeat) << 1)
    }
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
    /// The screen effects of the frames (batocera themes' `screenshader`
    /// elements; empty otherwise), recorded after the display list.
    effects: Vec<ScreenEffectRegion>,
    /// The effects changed since the frame on display was drawn.
    effects_changed: bool,
    /// The swapchain images are created copyable (`TRANSFER_SRC`), which
    /// the effects need: asked for by the first effect, kept afterwards.
    transfer_src: bool,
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
            effects: Vec::new(),
            effects_changed: false,
            transfer_src: false,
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
        // The surface may offer other formats now (moved to another
        // display): the render pass and the pipelines are made for one, so
        // a new choice gets a new painter (textures are uploaded again, as
        // after a restart).
        // SAFETY: the surface and the physical device belong to the
        // instance.
        let formats = unsafe {
            self.surface
                .loader
                .get_physical_device_surface_formats(self.device.physical, self.surface.surface)
        }
        .unwrap_or_default();
        if let Some(format) = changed_surface_format(self.format, &formats) {
            info!(
                "Vulkan swapchain: {:?} ({:?}) instead of {:?}",
                format.format, format.color_space, self.format.format
            );
            self.painter = Painter::new(
                &self.device,
                format.format,
                vk::ImageLayout::PRESENT_SRC_KHR,
            )?;
            self.format = format;
        }
        let (w, h) = self.display.window.vulkan_drawable_size();
        let params = SwapchainParams {
            instance: &self.instance.instance,
            device: &self.device,
            surface: &self.surface,
            format: self.format,
            present_mode: self.present_mode,
            render_pass: self.painter.render_pass,
            drawable: (w, h),
            transfer_src: self.transfer_src,
        };
        let new = Swapchain::new(
            &params,
            old.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.handle),
        );
        drop(old);
        self.swapchain = new?;
        if let Some(sc) = &self.swapchain
            && self.transfer_src
            && !sc.copyable
        {
            error!("Vulkan: the swapchain images can't be copied: screen effects are not drawn");
        }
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
        let cb = self
            .painter
            .record(slot, list, sc.framebuffers[index], sc.extent, &geometry)?;
        if sc.copyable {
            self.painter.record_screen_effects(
                cb,
                sc.images[index],
                sc.framebuffers[index],
                sc.extent,
                &geometry,
                &self.effects,
            );
        }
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
    /// The VIDEO DRIVER rows (Batocera has no Vulkan renderer): the API
    /// and the device's name.
    fn driver_information(&mut self) -> Vec<(String, String)> {
        let mut info = vec![("GRAPHICS API".to_owned(), "VULKAN".to_owned())];
        if !self.device.name.is_empty() {
            info.push(("RENDERER".to_owned(), self.device.name.clone()));
        }
        info
    }

    /// Draws the frame and presents it (`swapBuffers`), repainting
    /// everything like the GL backends; but a frame drawing exactly what
    /// the window shows (the same display list as the previous frame,
    /// which was presented, nothing invalidated the window since: `force`,
    /// and the swapchain needs no recreation) is neither drawn nor
    /// presented: the presentation engine keeps showing the last image.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force
            && self.shown
            && !self.recreate
            && !self.effects_changed
            && list == prev
            && !self.window_resized()
        {
            self.last_swap = Swap::Unchanged;
            return;
        }
        self.effects_changed = false;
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

    fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
        if effects == self.effects.as_slice() {
            return;
        }
        self.effects.clear();
        self.effects.extend_from_slice(effects);
        self.effects_changed = true;
        if effects.is_empty() {
            self.effects = Vec::new();
            self.painter.drop_screen_effects();
        } else if !self.transfer_src {
            // the regions are copied out of the swapchain images
            self.transfer_src = true;
            self.recreate = true;
        }
    }

    /// Draws the frame on display (`shown`) again, without its screen
    /// effects (the software renderer's frame is clean of them too), into
    /// an offscreen image of the screen and reads it back.
    fn capture_shown(&mut self, shown: &DisplayList, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        match self.painter.capture(shown, &self.display.geometry, f) {
            Ok(done) => done,
            Err(e) => {
                error!("Vulkan: {e}");
                false
            }
        }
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
    use crate::test_support::geometry;

    const EXTENT: vk::Extent2D = vk::Extent2D {
        width: 1000,
        height: 800,
    };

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
                let w = g.screen_rect_to_window(Rect::new(x, y, 1, 1));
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
                Some(g.screen_rect_to_window(clip)),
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
    fn regions_are_written_tightly_packed() {
        use crate::core::renderer::Pixels;
        // 3 x 2 texels
        let rgba = Pixels::Rgba(vec![1, 2, 3, 0x8011_2233, 5, 0xFF00_00FF]);
        let mut out = [0u8; 8];
        painter::write_region(
            &rgba,
            3,
            Rect::new(0, 1, 2, 1),
            RgbaUpload::Convert,
            &mut out,
        );
        assert_eq!(out, [0x11, 0x22, 0x33, 0x80, 0, 0, 5, 0]);
        let mut out = [0u8; 8];
        painter::write_region(&rgba, 3, Rect::new(2, 0, 1, 2), RgbaUpload::Bgra, &mut out);
        assert_eq!(&out[..4], &3u32.to_ne_bytes());
        assert_eq!(&out[4..], &0xFF00_00FFu32.to_ne_bytes());
        let alpha = Pixels::Alpha(vec![1, 2, 3, 4, 5, 6]);
        let mut out = [0u8; 4];
        painter::write_region(&alpha, 3, Rect::new(1, 0, 2, 2), RgbaUpload::Bgra, &mut out);
        assert_eq!(out, [2, 3, 5, 6]);
    }

    #[test]
    fn samplers_cover_filter_and_wrap_combinations() {
        let all: Vec<usize> = [(false, false), (true, false), (false, true), (true, true)]
            .iter()
            .map(|&(l, r)| sampler_index(l, r, false))
            .collect();
        assert_eq!(all, [0, 1, 2, 3]);
        // Batocera's smooth samplers ignore ES's minification flag
        let smooth: Vec<usize> = [(false, false), (true, false), (false, true), (true, true)]
            .iter()
            .map(|&(l, r)| sampler_index(l, r, true))
            .collect();
        assert_eq!(smooth, [4, 4, 5, 5]);
    }

    const SHADERS: [(&str, &[u8]); 6] = [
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
        (
            "effect.vert",
            include_bytes!("vulkan/shaders/effect.vert.spv"),
        ),
        (
            "effect.frag",
            include_bytes!("vulkan/shaders/effect.frag.spv"),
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

    /// A module's header without its generator word, and its instructions
    /// with the decorations sorted: they have no order of their own, and
    /// glslc's versions write them in different ones.
    fn comparable(module: &[u32]) -> (Vec<u32>, Vec<&[u32]>) {
        const OP_DECORATE: u32 = 71;
        const OP_MEMBER_DECORATE: u32 = 72;
        let (header, mut rest) = module.split_at(5);
        let mut header = header.to_vec();
        header[2] = 0;
        let mut instructions = Vec::new();
        while let Some(&first) = rest.first() {
            let (instruction, tail) = rest.split_at((first >> 16) as usize);
            instructions.push(instruction);
            rest = tail;
        }
        let decoration = |i: &&[u32]| matches!(i[0] & 0xffff, OP_DECORATE | OP_MEMBER_DECORATE);
        for run in instructions.chunk_by_mut(|a, b| decoration(a) && decoration(b)) {
            if decoration(&run[0]) {
                run.sort_unstable();
            }
        }
        (header, instructions)
    }

    /// Recompiles the GLSL sources with glslc (when installed) and checks
    /// that the committed SPIR-V is up to date, whatever glslc's version
    /// ([`comparable`]).
    #[test]
    fn committed_spirv_matches_sources() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/core/backend/vulkan/shaders");
        if std::process::Command::new("glslc")
            .arg("--version")
            .output()
            .is_err()
        {
            crate::test_support::skip("glslc", "glslc not installed (Debian package glslc)");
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
            let fresh = words(&std::fs::read(&out).expect("compiled SPIR-V"));
            assert!(
                comparable(&fresh) == comparable(&words(spv)),
                "{name}.spv is stale: run scripts/build-shaders.sh"
            );
        }
    }
}
