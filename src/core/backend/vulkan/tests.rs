//! Headless rendering tests. The painter draws into an offscreen image on
//! every Vulkan device of the machine (lavapipe, GPUs), the image is read
//! back and compared with the software backend's frame for the same display
//! list, recorded through the renderer API. Skipped when no Vulkan loader
//! or device is available.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use ash::vk;

use super::context::{DeviceBox, InstanceBox, VALIDATION_ERRORS, device_count, find_memory_type};
use super::effects::capture_geometry;
use super::painter::Painter;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::effects::{ScreenEffect, ScreenEffectRegion};
use crate::core::renderer::software::{SoftwareBackend, Surface};
use crate::core::renderer::{
    self, Backend, Blend, DisplayList, DrawCmd, Geometry, Rect, Texture, TextureRef, TextureType,
    Vertex,
};

/// Largest per-channel difference accepted between the GPU and the
/// software rasterizer: both compute `src * f + dst * g` and texel × color
/// products, the GPU in floats rounded once to 8 bits, the software backend
/// with 8-bit fixed-point products each rounded, and gradients with an
/// 8-bit interpolation weight.
const TOLERANCE: u32 = 2;

// ---------------------------------------------------------------------------
// Offscreen target

/// A painter drawing into a host-readable offscreen image.
struct Offscreen {
    painter: Painter,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    readback: vk::Buffer,
    readback_memory: vk::DeviceMemory,
    extent: vk::Extent2D,
    device: DeviceBox,
    _instance: InstanceBox,
}

const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;

/// Serializes the tests: creating and destroying instances from several
/// threads at once crashes inside the Vulkan loader while it negotiates
/// with the NVIDIA ICD (seen with loader 1.4.363 and driver 580). The
/// backend itself only uses Vulkan from the main thread.
static VK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    VK_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn load_instance() -> Option<InstanceBox> {
    // SAFETY: loading the system Vulkan loader runs its initialization.
    let entry = match unsafe { ash::Entry::load() } {
        Ok(e) => e,
        Err(e) => {
            crate::test_support::skip("vulkan", format_args!("no Vulkan loader ({e})"));
            return None;
        }
    };
    match InstanceBox::new(entry, &[], true) {
        Ok(i) => Some(i),
        Err(e) => {
            crate::test_support::skip("vulkan", &e);
            None
        }
    }
}

/// Number of devices able to render offscreen.
fn devices() -> usize {
    load_instance().map_or(0, |i| device_count(&i.instance))
}

impl Offscreen {
    fn new(index: usize, width: u32, height: u32) -> Self {
        let instance = load_instance().expect("Vulkan instance");
        let device = DeviceBox::new(&instance.instance, None, Some(index)).expect("Vulkan device");
        let painter =
            Painter::new(&device, FORMAT, vk::ImageLayout::TRANSFER_SRC_OPTIMAL).expect("painter");
        let d = &device.device;
        let extent = vk::Extent2D { width, height };
        // SAFETY: valid create infos on a live device.
        unsafe {
            let image = d
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(FORMAT)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(
                            vk::ImageUsageFlags::COLOR_ATTACHMENT
                                | vk::ImageUsageFlags::TRANSFER_SRC,
                        )
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .unwrap();
            let req = d.get_image_memory_requirements(image);
            let memory = d
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(
                            find_memory_type(
                                &device.memory,
                                req.memory_type_bits,
                                vk::MemoryPropertyFlags::empty(),
                            )
                            .unwrap(),
                        ),
                    None,
                )
                .unwrap();
            d.bind_image_memory(image, memory, 0).unwrap();
            let view = d
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(FORMAT)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .level_count(1)
                                .layer_count(1),
                        ),
                    None,
                )
                .unwrap();
            let attachments = [view];
            let framebuffer = d
                .create_framebuffer(
                    &vk::FramebufferCreateInfo::default()
                        .render_pass(painter.render_pass)
                        .attachments(&attachments)
                        .width(width)
                        .height(height)
                        .layers(1),
                    None,
                )
                .unwrap();
            let readback = d
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(u64::from(width * height * 4))
                        .usage(vk::BufferUsageFlags::TRANSFER_DST),
                    None,
                )
                .unwrap();
            let req = d.get_buffer_memory_requirements(readback);
            let readback_memory = d
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(
                            find_memory_type(
                                &device.memory,
                                req.memory_type_bits,
                                vk::MemoryPropertyFlags::HOST_VISIBLE
                                    | vk::MemoryPropertyFlags::HOST_COHERENT,
                            )
                            .unwrap(),
                        ),
                    None,
                )
                .unwrap();
            d.bind_buffer_memory(readback, readback_memory, 0).unwrap();
            Self {
                painter,
                image,
                memory,
                view,
                framebuffer,
                readback,
                readback_memory,
                extent,
                device,
                _instance: instance,
            }
        }
    }

    /// Draws `cmds` placed by `g`, returns the window pixels as
    /// `0x00RRGGBB`.
    fn render(&mut self, cmds: &[DrawCmd], g: &Geometry) -> Vec<u32> {
        self.render_with(cmds, g, &[])
    }

    /// [`render`](Self::render) with screen effects.
    fn render_with(
        &mut self,
        cmds: &[DrawCmd],
        g: &Geometry,
        effects: &[ScreenEffectRegion],
    ) -> Vec<u32> {
        let slot = self.painter.begin_frame().unwrap();
        let cb = self
            .painter
            .record(
                slot,
                &renderer::DisplayList::from_cmds(cmds),
                self.framebuffer,
                self.extent,
                g,
            )
            .unwrap();
        self.painter.record_screen_effects(
            cb,
            self.image,
            self.framebuffer,
            self.extent,
            g,
            effects,
        );
        let d = &self.device.device;
        let (w, h) = (self.extent.width, self.extent.height);
        // SAFETY: recording; the render pass left the image in
        // TRANSFER_SRC_OPTIMAL with a dependency on the transfer stage.
        unsafe {
            d.cmd_copy_image_to_buffer(
                cb,
                self.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.readback,
                &[vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width: w,
                        height: h,
                        depth: 1,
                    })],
            );
            d.cmd_pipeline_barrier(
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
        self.painter.submit(slot, None, None).unwrap();
        self.painter.wait_idle();
        let n = (w * h) as usize;
        // SAFETY: the copy is complete (fence waited); the memory is
        // host-visible and coherent, `n * 4` bytes long.
        unsafe {
            let ptr = d
                .map_memory(
                    self.readback_memory,
                    0,
                    vk::WHOLE_SIZE,
                    vk::MemoryMapFlags::empty(),
                )
                .unwrap()
                .cast::<u8>();
            let bytes = std::slice::from_raw_parts(ptr, n * 4);
            let out = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]))
                .collect();
            d.unmap_memory(self.readback_memory);
            out
        }
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        let d = &self.device.device;
        // SAFETY: the device is idle after the wait; the painter, device
        // and instance are dropped after this, in that order.
        unsafe {
            let _ = d.device_wait_idle();
            d.destroy_framebuffer(self.framebuffer, None);
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
            d.destroy_buffer(self.readback, None);
            d.free_memory(self.readback_memory, None);
        }
    }
}

// ---------------------------------------------------------------------------
// Reference rendering

/// A backend keeping the display list it is handed.
struct Recorder(Rc<RefCell<Vec<DrawCmd>>>);

impl Backend for Recorder {
    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        *self.0.borrow_mut() = cmds.to_vec();
    }
}

struct NoSurface;

impl Surface for NoSurface {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
}

/// Records the display list drawn by `draw` through the renderer API.
fn record(g: &Geometry, draw: impl FnOnce()) -> Vec<DrawCmd> {
    let out = Rc::new(RefCell::new(Vec::new()));
    renderer::init(*g, Box::new(Recorder(out.clone())));
    draw();
    renderer::swap_buffers();
    renderer::deinit();
    out.take()
}

/// The software backend's frame for `cmds`.
fn software(cmds: &[DrawCmd], g: &Geometry) -> Vec<u32> {
    let mut sw = SoftwareBackend::new(g.screen_width, g.screen_height, Box::new(NoSurface));
    sw.render(cmds, true);
    sw.frame().iter().map(|p| p & 0x00FF_FFFF).collect()
}

/// Compares a window-sized GPU frame with the software frame placed by
/// `g` (black outside the screen area). `skip` excludes screen pixels.
/// Returns the largest channel difference seen.
fn compare(
    what: &str,
    gpu: &[u32],
    reference: &[u32],
    g: &Geometry,
    skip: &dyn Fn(i32, i32) -> bool,
) -> u32 {
    let (ww, wh) = (g.window_width, g.window_height);
    let mut worst = 0;
    let mut bad = Vec::new();
    for wy in 0..wh {
        for wx in 0..ww {
            let (sx, sy) = g.window_to_screen(wx, wy);
            let inside = sx >= 0 && sy >= 0 && sx < g.screen_width && sy < g.screen_height;
            if inside && skip(sx, sy) {
                continue;
            }
            let expected = if inside {
                reference[(sy * g.screen_width + sx) as usize]
            } else {
                0
            };
            let got = gpu[(wy * ww + wx) as usize];
            let diff = (0..3)
                .map(|c| ((got >> (c * 8)) & 0xFF).abs_diff((expected >> (c * 8)) & 0xFF))
                .max()
                .unwrap_or(0);
            worst = worst.max(diff);
            if diff > TOLERANCE && bad.len() < 8 {
                bad.push(format!(
                    "window ({wx},{wy}) screen ({sx},{sy}): {got:06X} vs {expected:06X}"
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{what}: GPU differs from the software backend:\n{}",
        bad.join("\n")
    );
    worst
}

// ---------------------------------------------------------------------------
// Scenes

const SW: i32 = 64;
const SH: i32 = 48;

/// The screen inside a larger window, offset and rotated.
fn geometry(rotate: i32) -> Geometry {
    let (ww, wh) = if rotate % 2 == 0 { (80, 60) } else { (60, 80) };
    Geometry {
        window_width: ww,
        window_height: wh,
        screen_width: SW,
        screen_height: SH,
        screen_offset_x: 3,
        screen_offset_y: 5,
        screen_rotate: rotate,
    }
}

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, uv: [f32; 4], col: u32) -> [Vertex; 4] {
    [
        Vertex::new(Vec2::new(x0, y0), Vec2::new(uv[0], uv[1]), col),
        Vertex::new(Vec2::new(x0, y1), Vec2::new(uv[0], uv[3]), col),
        Vertex::new(Vec2::new(x1, y0), Vec2::new(uv[2], uv[1]), col),
        Vertex::new(Vec2::new(x1, y1), Vec2::new(uv[2], uv[3]), col),
    ]
}

const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// Deterministic pseudo-random bytes.
fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

struct Textures {
    rgba: TextureRef,
    glyphs: TextureRef,
    tiles: TextureRef,
    checker: TextureRef,
}

fn textures() -> Textures {
    // RGBA with every kind of alpha.
    let mut rgba = noise(4 * 4 * 4, 7);
    rgba[3] = 255;
    rgba[7] = 0;
    // A checkerboard for 2:1 linear minification.
    let checker: Vec<u8> = (0..8 * 8)
        .flat_map(|i| {
            let v = if (i % 8 + i / 8) % 2 == 0 { 255 } else { 0 };
            [v, v, v, 255]
        })
        .collect();
    Textures {
        rgba: Texture::new(TextureType::Rgba, false, false, 4, 4, Some(&rgba)),
        glyphs: Texture::new(
            TextureType::Alpha,
            false,
            false,
            16,
            8,
            Some(&noise(128, 3)),
        ),
        tiles: Texture::new(TextureType::Rgba, true, true, 2, 2, Some(&noise(16, 11))),
        checker: Texture::new(TextureType::Rgba, true, false, 8, 8, Some(&checker)),
    }
}

/// Rectangles: opaque, translucent, both gradient directions (ES quirk:
/// `horizontal_gradient == true` is top-to-bottom).
fn scene_rects() {
    renderer::draw_rect(2.0, 2.0, 30.0, 20.0, 0x3060_90FF, 0x3060_90FF);
    renderer::draw_rect(10.0, 8.0, 40.0, 30.0, 0xFF80_2080, 0xFF80_2080);
    renderer::draw_rect_ex(
        34.0,
        2.0,
        28.0,
        16.0,
        0xFF00_00FF,
        0x0000_FFFF,
        true,
        Blend::SrcAlpha,
        Blend::OneMinusSrcAlpha,
    );
    renderer::draw_rect_ex(
        4.0,
        30.0,
        56.0,
        14.0,
        0x00FF_00FF,
        0xFFFF_FF40,
        false,
        Blend::SrcAlpha,
        Blend::OneMinusSrcAlpha,
    );
}

/// Textured quads: 1:1, magnified (nearest), tinted, tiled (repeat), a
/// 2:1 linear minification, and glyphs from an alpha atlas.
fn scene_textures(t: &Textures) {
    renderer::draw_rect(0.0, 0.0, 64.0, 48.0, 0x4040_40FF, 0x4040_40FF);
    renderer::bind_texture(Some(&t.rgba));
    renderer::draw_triangle_strips(&quad(1.0, 1.0, 5.0, 5.0, FULL_UV, 0xFFFF_FFFF));
    renderer::draw_triangle_strips(&quad(8.0, 1.0, 20.0, 13.0, FULL_UV, 0xFFFF_FFFF));
    renderer::draw_triangle_strips(&quad(22.0, 1.0, 34.0, 13.0, FULL_UV, 0x80FF_40C0));
    renderer::bind_texture(Some(&t.tiles));
    renderer::draw_triangle_strips(&quad(
        36.0,
        1.0,
        46.0,
        11.0,
        [0.0, 0.0, 2.5, 2.5],
        0xFFFF_FFFF,
    ));
    renderer::bind_texture(Some(&t.checker));
    renderer::draw_triangle_strips(&quad(50.0, 1.0, 54.0, 5.0, FULL_UV, 0xFFFF_FFFF));
    // Text: glyph cells of the 16x8 atlas, drawn 1:1, as Font does.
    renderer::bind_texture(Some(&t.glyphs));
    for (i, col) in [0xFFFF_FFFF, 0x20E0_40FF, 0xFFC0_0080].iter().enumerate() {
        let x = 2.0 + 18.0 * i as f32;
        let u0 = (i * 4) as f32 / 16.0;
        let uv = [u0, 0.0, u0 + 0.5, 1.0];
        renderer::draw_triangle_strips(&quad(x, 20.0, x + 8.0, 28.0, uv, *col));
    }
    // A magnified glyph.
    renderer::draw_triangle_strips(&quad(2.0, 30.0, 34.0, 46.0, FULL_UV, 0xFFFF_FFFF));
    renderer::bind_texture(None);
}

/// `ComponentList`'s selector bar over content: an inverting rectangle
/// then an additive one; and a multiply blend (created on demand).
fn scene_selector(t: &Textures) {
    renderer::draw_rect(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, 0x2040_60FF);
    renderer::bind_texture(Some(&t.glyphs));
    renderer::draw_triangle_strips(&quad(4.0, 10.0, 36.0, 26.0, FULL_UV, 0xFFFF_FFFF));
    renderer::draw_rect_ex(
        0.0,
        12.0,
        64.0,
        12.0,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
        false,
        Blend::OneMinusDstColor,
        Blend::Zero,
    );
    renderer::draw_rect_ex(
        0.0,
        12.0,
        64.0,
        12.0,
        0x7777_77FF,
        0x7777_77FF,
        false,
        Blend::One,
        Blend::One,
    );
    renderer::draw_rect_ex(
        40.0,
        30.0,
        20.0,
        14.0,
        0x80C0_FFFF,
        0x80C0_FFFF,
        false,
        Blend::DstColor,
        Blend::Zero,
    );
}

/// Nested clip rectangles.
fn scene_clip(t: &Textures) {
    renderer::push_clip_rect(Vec2i::new(5, 4), Vec2i::new(40, 30));
    renderer::draw_rect(0.0, 0.0, 64.0, 48.0, 0x8080_FFFF, 0x8080_FFFF);
    renderer::push_clip_rect(Vec2i::new(20, 10), Vec2i::new(60, 10));
    renderer::bind_texture(Some(&t.rgba));
    renderer::draw_triangle_strips(&quad(0.0, 0.0, 64.0, 48.0, FULL_UV, 0xFFFF_FFFF));
    renderer::bind_texture(None);
    renderer::pop_clip_rect();
    renderer::draw_rect(30.0, 25.0, 30.0, 20.0, 0xFF00_00FF, 0xFF00_00FF);
    renderer::pop_clip_rect();
    renderer::draw_rect(50.0, 40.0, 20.0, 20.0, 0x00FF_00FF, 0x00FF_00FF);
}

/// A rotated quad (`rotate_z`, the generic triangle path of the software
/// backend), placed so that no pixel center lies on an edge.
fn scene_rotated() {
    let mut m = Transform::IDENTITY;
    m.translate(Vec3::new(32.0, 24.0, 0.0));
    m.rotate_z(0.4);
    renderer::set_matrix(&m);
    renderer::draw_rect(-12.3, -9.2, 24.0, 18.0, 0xE0A0_20FF, 0xE0A0_20FF);
    renderer::set_matrix(&Transform::IDENTITY);
}

/// `ComponentGrid`'s separator lines: horizontal and vertical lines
/// through pixel centers.
const LINES: [(f32, f32, f32, f32); 3] = [
    (4.5, 10.5, 60.5, 10.5),
    (20.5, 2.5, 20.5, 44.5),
    (4.5, 40.5, 40.5, 40.5),
];

fn scene_lines() {
    let mut verts = Vec::new();
    for (x0, y0, x1, y1) in LINES {
        verts.push(Vertex::new(Vec2::new(x0, y0), Vec2::ZERO, 0xC0C0_C0FF));
        verts.push(Vertex::new(Vec2::new(x1, y1), Vec2::ZERO, 0xC0C0_C0FF));
    }
    renderer::draw_lines(&verts);
}

/// Line end points: GPUs leave out the last pixel of a line (diamond-exit
/// rule), the software backend's Bresenham draws both ends.
fn line_end(x: i32, y: i32) -> bool {
    LINES.iter().any(|&(x0, y0, x1, y1)| {
        (x, y) == (x1 as i32, y1 as i32) || (x, y) == (x0 as i32, y0 as i32)
    })
}

/// A named scene, and the screen pixels its comparison skips.
type Scene<'a> = (&'a str, Box<dyn Fn() + 'a>, &'a dyn Fn(i32, i32) -> bool);

fn no_skip(_: i32, _: i32) -> bool {
    false
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn renders_like_the_software_backend_on_every_device() {
    let _guard = lock();
    let n = devices();
    if n == 0 {
        crate::test_support::skip("vulkan", "no Vulkan device");
        return;
    }
    let errors_before = VALIDATION_ERRORS.load(Ordering::Relaxed);
    let t = textures();
    eprintln!(
        "Vulkan validation layer: {}",
        if load_instance().is_some_and(|i| i.validation) {
            "enabled"
        } else {
            "not installed"
        }
    );
    for index in 0..n {
        let g0 = geometry(0);
        let mut target = Offscreen::new(index, 80, 80);
        let name = target.device.name.clone();
        let mut worst = 0;
        for rotate in 0..4 {
            let g = geometry(rotate);
            target.extent = vk::Extent2D {
                width: g.window_width as u32,
                height: g.window_height as u32,
            };
            let scenes: [Scene<'_>; 6] = [
                ("rects", Box::new(scene_rects), &no_skip),
                ("textures", Box::new(|| scene_textures(&t)), &no_skip),
                ("selector", Box::new(|| scene_selector(&t)), &no_skip),
                ("clip", Box::new(|| scene_clip(&t)), &no_skip),
                ("rotated", Box::new(scene_rotated), &no_skip),
                ("lines", Box::new(scene_lines), &line_end),
            ];
            for (what, draw, skip) in &scenes {
                let cmds = record(&g, draw);
                let gpu = target.render(&cmds, &g);
                let reference = software(&cmds, &g);
                let what = format!("{name}: {what}, rotate {rotate}");
                worst = worst.max(compare(&what, &gpu, &reference, &g, *skip));
            }
        }
        eprintln!("{name}: matches the software backend, largest channel difference {worst}");
        // Only the pairs ES uses were needed, plus the multiply blend.
        assert_eq!(target.painter.pipeline_count(), 10, "{name}");
        // The same frame twice: textures are uploaded once.
        let cmds = record(&g0, || scene_textures(&t));
        target.extent = vk::Extent2D {
            width: 80,
            height: 60,
        };
        let first = target.render(&cmds, &g0);
        assert_eq!(target.render(&cmds, &g0), first, "{name}");
    }
    assert_eq!(
        VALIDATION_ERRORS.load(Ordering::Relaxed),
        errors_before,
        "Vulkan validation errors"
    );
}

/// Overlapping regions of every effect, two partly off the screen.
fn screen_effects() -> Vec<ScreenEffectRegion> {
    let region = |rect, effect| ScreenEffectRegion {
        rect,
        effect,
        screen_height: SH,
    };
    vec![
        region(
            Rect::new(2, 2, 30, 20),
            ScreenEffect::Grayscale {
                colorize: 0xFFA0_40FF,
            },
        ),
        region(
            Rect::new(20, 14, 40, 30),
            ScreenEffect::Negative { saturation: 0.6 },
        ),
        region(
            Rect::new(-4, 25, 72, 30),
            ScreenEffect::Scanlines { saturation: 1.3 },
        ),
        region(
            Rect::new(40, 0, 24, 12),
            ScreenEffect::Grayscale { colorize: 0 },
        ),
        region(
            Rect::new(44, 30, 10, 10),
            ScreenEffect::Scanlines { saturation: 1.0 },
        ),
        region(
            Rect::new(50, -6, 30, 10),
            ScreenEffect::Negative { saturation: 1.0 },
        ),
    ]
}

/// A software backend surface keeping the frame presented (with the
/// screen effects applied).
struct Keep(Rc<RefCell<Vec<u32>>>);

impl Surface for Keep {
    fn present(&mut self, frame: &[u32], _: i32, _: i32, _: Rect) {
        *self.0.borrow_mut() = frame.to_vec();
    }
}

/// The software backend's frame for `cmds` with `effects`.
fn software_with(cmds: &[DrawCmd], g: &Geometry, effects: &[ScreenEffectRegion]) -> Vec<u32> {
    let presented = Rc::new(RefCell::new(Vec::new()));
    let mut sw = SoftwareBackend::new(
        g.screen_width,
        g.screen_height,
        Box::new(Keep(presented.clone())),
    );
    sw.set_screen_effects(effects);
    sw.render(cmds, true);
    presented.take().iter().map(|p| p & 0x00FF_FFFF).collect()
}

/// `effects` applied by the software renderer's code to a window-sized
/// GPU frame (screen pixels only).
fn apply_effects(gpu: &[u32], g: &Geometry, effects: &[ScreenEffectRegion]) -> Vec<u32> {
    let mut out = gpu.to_vec();
    for wy in 0..g.window_height {
        for wx in 0..g.window_width {
            let (sx, sy) = g.window_to_screen(wx, wy);
            if sx < 0 || sy < 0 || sx >= g.screen_width || sy >= g.screen_height {
                continue;
            }
            let i = (wy * g.window_width + wx) as usize;
            let mut px = [out[i] | 0xFF00_0000];
            for e in effects {
                e.apply(&mut px, sx, sy);
            }
            out[i] = px[0] & 0x00FF_FFFF;
        }
    }
    out
}

/// Compares a screen-sized capture with the software frame.
fn compare_screen(what: &str, captured: &[u32], reference: &[u32]) {
    assert_eq!(captured.len(), reference.len(), "{what}");
    for (i, (&c, &r)) in captured.iter().zip(reference).enumerate() {
        let diff = (0..3)
            .map(|k| ((c >> (k * 8)) & 0xFF).abs_diff((r >> (k * 8)) & 0xFF))
            .max()
            .unwrap_or(0);
        assert!(
            diff <= TOLERANCE && c >> 24 == 0xFF,
            "{what}: pixel ({}, {}): {c:08X} vs {r:06X}",
            i as i32 % SW,
            i as i32 / SW
        );
    }
}

#[test]
fn screen_effects_and_capture_match_the_software_backend_on_every_device() {
    let _guard = lock();
    let n = devices();
    if n == 0 {
        crate::test_support::skip("vulkan", "no Vulkan device");
        return;
    }
    let errors_before = VALIDATION_ERRORS.load(Ordering::Relaxed);
    let t = textures();
    let effects = screen_effects();
    for index in 0..n {
        let mut target = Offscreen::new(index, 80, 80);
        let name = target.device.name.clone();
        let mut worst = 0;
        for rotate in 0..4 {
            let g = geometry(rotate);
            target.extent = vk::Extent2D {
                width: g.window_width as u32,
                height: g.window_height as u32,
            };
            let cmds = record(&g, || {
                scene_rects();
                scene_textures(&t);
            });
            let clean = target.render(&cmds, &g);
            // nothing is created before a frame shows an effect
            if rotate == 0 {
                assert_eq!(target.painter.screen_effects_state(), (false, 0), "{name}");
            }
            let with_effects = target.render_with(&cmds, &g, &effects);
            let what = format!("{name}: effects, rotate {rotate}");
            // the software renderer's effects on the GPU's frame: exact
            // (32-bit float arithmetic on the integers of the fixed point)
            assert!(
                with_effects == apply_effects(&clean, &g, &effects),
                "{what}: not the software renderer's effects"
            );
            worst = worst.max(compare(
                &what,
                &with_effects,
                &software_with(&cmds, &g, &effects),
                &g,
                &no_skip,
            ));
            // the next frames are clean again
            assert_eq!(target.render(&cmds, &g), clean, "{what}");
        }
        // the copy image is as large as the largest region on the screen
        let (created, bytes) = target.painter.screen_effects_state();
        assert!(created && bytes >= 64 * 30 * 4, "{name}: {bytes}");
        target.painter.drop_screen_effects();
        assert_eq!(target.painter.screen_effects_state(), (false, 0), "{name}");

        // captures: the screen alone, unrotated, read back
        for rotate in [0, 1] {
            let g = geometry(rotate);
            let cmds = record(&g, || scene_textures(&t));
            let list = DisplayList::from_cmds(&cmds);
            let mut captured = None;
            let done = target
                .painter
                .capture(&list, &g, &mut |f, w, h| {
                    captured = Some((f.to_vec(), w, h))
                })
                .expect("capture");
            assert!(done, "{name}");
            let (frame, w, h) = captured.expect("captured frame");
            assert_eq!((w, h), (SW, SH), "{name}");
            compare_screen(&format!("{name}: capture"), &frame, &software(&cmds, &g));
            // the same pixels as a frame drawn for the screen alone
            let cg = capture_geometry(&g);
            target.extent = vk::Extent2D {
                width: SW as u32,
                height: SH as u32,
            };
            let drawn = target.render(&cmds, &cg);
            let frame: Vec<u32> = frame.iter().map(|p| p & 0x00FF_FFFF).collect();
            assert!(frame == drawn, "{name}: capture, rotate {rotate}");
        }
        eprintln!(
            "{name}: screen effects match the software backend, largest channel difference {worst}"
        );
    }
    assert_eq!(
        VALIDATION_ERRORS.load(Ordering::Relaxed),
        errors_before,
        "Vulkan validation errors"
    );
}

#[test]
fn atlas_updates_and_dropped_textures_follow_the_frames() {
    let _guard = lock();
    if devices() == 0 {
        crate::test_support::skip("vulkan", "no Vulkan device");
        return;
    }
    let errors_before = VALIDATION_ERRORS.load(Ordering::Relaxed);
    let g = geometry(0);
    let mut target = Offscreen::new(0, 80, 60);
    let atlas = Texture::new(TextureType::Alpha, false, false, 8, 8, None);
    let draw = |atlas: &TextureRef| {
        record(&g, || {
            renderer::bind_texture(Some(atlas));
            renderer::draw_triangle_strips(&quad(0.0, 0.0, 16.0, 16.0, FULL_UV, 0xFFFF_FFFF));
        })
    };
    let mut cmds = draw(&atlas);
    let gpu = target.render(&cmds, &g);
    compare("empty atlas", &gpu, &software(&cmds, &g), &g, &no_skip);
    assert!(atlas.gpu_handle().is_some());
    assert_eq!(target.painter.live_textures(), 1);

    // A glyph is added: the texture's version changes and the image is
    // refreshed while the previous frame may still be in flight.
    atlas.update(2, 2, 3, 3, &[255; 9]);
    cmds = draw(&atlas);
    let gpu = target.render(&cmds, &g);
    compare("updated atlas", &gpu, &software(&cmds, &g), &g, &no_skip);
    assert_eq!(gpu[(5 + 4) * 80 + 3 + 4], 0xFF_FFFF);
    assert_eq!(target.painter.live_textures(), 1);

    // Dropped textures are destroyed once no frame in flight can use them.
    drop(cmds);
    drop(atlas);
    for _ in 0..3 {
        target.render(&[], &g);
    }
    assert_eq!(target.painter.live_textures(), 0);

    // Many textures at once: more than one descriptor pool.
    let many: Vec<TextureRef> = (0..150u8)
        .map(|i| {
            Texture::new(
                TextureType::Rgba,
                false,
                false,
                1,
                1,
                Some(&[i, 0, 255 - i, 255]),
            )
        })
        .collect();
    let cmds = record(&g, || {
        for (i, t) in many.iter().enumerate() {
            let (x, y) = ((i % 15) as f32 * 4.0, (i / 15) as f32 * 4.0);
            renderer::bind_texture(Some(t));
            renderer::draw_triangle_strips(&quad(x, y, x + 4.0, y + 4.0, FULL_UV, 0xFFFF_FFFF));
        }
    });
    let gpu = target.render(&cmds, &g);
    compare("150 textures", &gpu, &software(&cmds, &g), &g, &no_skip);
    assert_eq!(target.painter.live_textures(), 150);
    drop(cmds);
    drop(many);
    for _ in 0..3 {
        target.render(&[], &g);
    }
    assert_eq!(target.painter.live_textures(), 0);
    assert_eq!(VALIDATION_ERRORS.load(Ordering::Relaxed), errors_before);
}

#[test]
fn textures_survive_a_backend_restart() {
    let _guard = lock();
    if devices() == 0 {
        crate::test_support::skip("vulkan", "no Vulkan device");
        return;
    }
    let g = geometry(0);
    let t = textures();
    let cmds = record(&g, || scene_textures(&t));
    let reference = software(&cmds, &g);
    // ES destroys and recreates the renderer around game launches: the
    // handles of the first device are recognized as stale.
    for _ in 0..2 {
        let mut target = Offscreen::new(0, 80, 60);
        let gpu = target.render(&cmds, &g);
        compare("after restart", &gpu, &reference, &g, &no_skip);
    }
}

/// The whole backend through SDL: window surface, swapchain, presentation,
/// destruction and re-creation, with SDL's offscreen video driver (SDL 3
/// based libSDL2 offers Vulkan there through VK_EXT_headless_surface). SDL
/// 2's own has no Vulkan: the X display is used then, when there is one.
#[test]
fn sdl_backend_presents_and_can_be_recreated() {
    use crate::core::backend::RendererKind;
    use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
    // the window icon is read through ResourceManager (global state)
    let _lock = crate::core::test_lock::lock();
    let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _vk_guard = lock();
    let errors_before = VALIDATION_ERRORS.load(Ordering::Relaxed);
    let t = textures();
    let mut drivers = vec!["offscreen"];
    if std::env::var_os("DISPLAY").is_some() {
        drivers.push("x11");
    }
    for round in 0..2 {
        let mut config = test_config(RendererKind::Vulkan);
        config.windowed = true;
        config.window_width = 80;
        config.window_height = 60;
        config.screen_width = SW;
        config.screen_height = SH;
        config.vsync = round == 0;
        let mut errors = Vec::new();
        let platform = drivers.iter().find_map(|driver| {
            sdl2::hint::set_with_priority("SDL_VIDEODRIVER", driver, &sdl2::hint::Hint::Override);
            crate::core::backend::sdl::create(&config)
                .map_err(|e| errors.push(format!("{driver}: {e}")))
                .ok()
        });
        let Some(mut platform) = platform else {
            crate::test_support::skip(
                "vulkan",
                format_args!("no Vulkan through SDL ({})", errors.join("; ")),
            );
            return;
        };
        // screen effects and captures through a swapchain: the images
        // are made copyable when the first effect shows
        let mut backend = platform.backend;
        let g = platform.geometry;
        let cmds = record(&g, || scene_textures(&t));
        let list = DisplayList::from_cmds(&cmds);
        backend.render_list(&list, &DisplayList::new(), true);
        backend.set_screen_effects(&screen_effects());
        backend.render_list(&list, &list, false);
        assert_ne!(backend.last_swap(), renderer::Swap::Unchanged);
        backend.render_list(&list, &list, false);
        assert_eq!(backend.last_swap(), renderer::Swap::Unchanged);
        let mut captured = None;
        assert!(backend.capture_shown(&list, &mut |f, w, h| {
            captured = Some((f.to_vec(), w, h));
        }));
        let (frame, w, h) = captured.expect("captured frame");
        assert_eq!((w, h), (SW, SH));
        compare_screen("SDL capture", &frame, &software(&cmds, &g));
        backend.set_screen_effects(&[]);
        backend.render_list(&list, &list, false);
        assert_ne!(backend.last_swap(), renderer::Swap::Unchanged);

        renderer::init(platform.geometry, backend);
        for _ in 0..4 {
            scene_textures(&t);
            renderer::swap_buffers();
        }
        assert!(t.glyphs.gpu_handle().is_some());
        drop(renderer::deinit());
        platform.events.shutdown();
    }
    assert_eq!(VALIDATION_ERRORS.load(Ordering::Relaxed), errors_before);
}
