---
type: Porting Notes
title: "Platform backend: Vulkan renderer"
description: Design of the Vulkan 1.0 renderer backend (an addition, not part of EmulationStation) and how its output is kept equal to the OpenGL and software backends.
tags: [backend, vulkan, renderer, sdl2, shaders]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T19:45:00Z }
sources:
  - id: es-renderer
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp
    title: ES Renderer.cpp (init, pushClipRect)
  - id: es-gles20
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GLES20.cpp
    title: ES Renderer_GLES20.cpp
  - id: es-componentlist
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentList.cpp
    title: ES ComponentList.cpp (selector bar blend factors)
  - id: es-componentgrid
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentGrid.cpp
    title: ES ComponentGrid.cpp (drawLines)
  - id: vk-spec
    resource: https://registry.khronos.org/vulkan/specs/1.0/html/vkspec.html
    title: Vulkan 1.0 specification
  - id: ash
    resource: https://github.com/ash-rs/ash/tree/0.38.0
    title: ash 0.38 Vulkan bindings
  - id: sdl-vulkan
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.4/include/SDL_vulkan.h
    title: SDL 2 SDL_vulkan.h
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
---

# Scope

| Rust file | Role |
|---|---|
| `src/core/backend/vulkan.rs` | `VulkanBackend` (SDL window, swapchain, presentation) and the pure helpers: projection, viewport, scissor, pipeline keys, texture formats |
| `src/core/backend/gpu.rs` | shared with the GL backends: ES's vertex layout (`GpuVertex`), batching (`build_batches`), texel conversions, partial-upload gathering |
| `src/core/backend/vulkan/context.rs` | instance (+ validation layer), physical device and queue family selection, logical device |
| `src/core/backend/vulkan/painter.rs` | render pass, pipelines, samplers, textures, per-frame command and vertex buffers: everything that draws a display list, independent of the target |
| `src/core/backend/vulkan/swapchain.rs` | surface format, present mode, extent and image count choice; swapchain, framebuffers, recreation |
| `src/core/backend/vulkan/effects.rs` | Batocera's screen effects (copy + fragment pass) and the frame read-back for the menu background (not in ES, see "Theme shaders") |
| `src/core/backend/vulkan/shaders/*.vert`, `*.frag` (+ `.spv`) | the GLSL sources and their committed SPIR-V |
| `src/core/backend/vulkan/tests.rs` | headless rendering compared with the software backend; SDL end-to-end test |
| `scripts/build-shaders.sh` | GLSL → SPIR-V with `glslc` |

This backend is not a port: ES only has OpenGL renderers[^es-gles20]. It
is selected with `RendererKind::Vulkan` on the SDL platform (Cargo feature
`vulkan`, which implies `sdl` and adds `ash`[^ash]). It draws the same
display list as the [GL backend](/porting/backend-sdl-gl.md) with the same
semantics, so a theme looks the same on every backend.

# Requirements

* Vulkan **1.0** core only, no device feature, one device extension
  (`VK_KHR_swapchain`) and the instance extensions SDL asks for
  (`SDL_Vulkan_GetInstanceExtensions`[^sdl-vulkan]). This covers Raspberry
  Pi 4/5 (Mesa v3dv), Mesa (radv, anv, nvk, turnip, lavapipe), NVIDIA, AMD
  and Intel drivers.
* Formats used: `R8_UNORM`, `B8G8R8A8_UNORM` (falls back to
  `R8G8B8A8_UNORM` with a conversion when not sampleable or on big-endian
  hosts), vertex formats `R32G32_SFLOAT` and `R8G8B8A8_UNORM`; all are
  mandatory in Vulkan 1.0[^vk-spec].
* Runtime: the system Vulkan loader (`libvulkan.so.1`), reached through
  SDL's `SDL_Vulkan_GetVkGetInstanceProcAddr` (SDL loads it when the window
  is created with `SDL_WINDOW_VULKAN`). Nothing is linked at build time.
* Debug builds enable `VK_LAYER_KHRONOS_validation` and
  `VK_EXT_debug_utils` when installed; messages go to the log.

# Design

## Mapping to ES's renderer

| ES (GL) | Vulkan backend |
|---|---|
| `getWindowFlags()` = `SDL_WINDOW_OPENGL` | `sdl::vulkan_window_flags` adds `SDL_WINDOW_VULKAN`; `SdlDisplay::open_with_flags` |
| `createContext` | `VulkanBackend::new`: instance with SDL's extensions, `SDL_Vulkan_CreateSurface`, device, surface format, present mode, painter, swapchain |
| `setSwapInterval` (1, then -1, else 0) | present mode: FIFO when `VSync`, otherwise MAILBOX, else IMMEDIATE, else FIFO (`choose_present_mode`) |
| `Renderer::init` viewport[^es-renderer] | `vulkan::viewport` = the screen rectangle placed by `Geometry::screen_rect_to_window`, set as the dynamic viewport (Vulkan's framebuffer origin is top-left: no `to_gl_rect` flip) |
| `Renderer::init` projection | `vulkan::projection`: GL's matrix (exact quarter turns) with the Y row negated, since Vulkan's clip-space Y points down; pushed once per frame as a 64-byte push constant |
| `setScissor` / scissor test off for a full-screen clip | `vulkan::scissor_rect`: the whole framebuffer for a full-screen clip, otherwise `screen_rect_to_window(clip)` clamped to the framebuffer (Vulkan requires a scissor and non-negative offsets) |
| `setupShaders` | three fragment shaders + one vertex shader, GLSL 4.50 compiled to SPIR-V 1.0 |
| `glBlendFunc` | pipeline blend state; one pipeline per (shader, primitive, src, dst) |
| `createTexture` / `updateTexture` / `destroyTexture` | lazy image creation through a staging buffer, refresh of the changed rectangle (`Texture::dirty_rect`) on version change; deferred destruction |
| `drawTriangleStrips` / `drawLines` | `TRIANGLE_STRIP` / `LINE_LIST` pipelines, batched |
| `swapBuffers` (`glClear` + `SDL_GL_SwapWindow`) | acquire, render pass clearing to black, submit, present |

## Swapchain format

`choose_surface_format` picks a UNORM format in the `SRGB_NONLINEAR` color
space, so the values the shaders write reach the display unchanged, as on
a GL default framebuffer (no `GL_FRAMEBUFFER_SRGB`): 8-bit first
(`B8G8R8A8`, `R8G8B8A8`, `A8B8G8R8`), then 10-bit, 16-bit and 5-6-5 UNORM
formats (a GL context on such a display quantizes the same way). An
`_SRGB` format would encode the output (lighter colors) and blend in
linear space; an HDR color space would reinterpret the values. Without a
UNORM sRGB format, a format that is not sRGB-encoded in that color space
is taken, then the first offered, with a warning. When the swapchain is
recreated the surface's formats are queried again: if the choice changed
(the window moved to another display), a new painter (render pass and
pipelines for the new format) replaces the old one, and textures are
uploaded again as after a restart (`changed_surface_format`).

## Frames

* Two frames in flight (`FRAMES_IN_FLIGHT`). Each slot owns a command pool
  and buffer, a fence (created signaled), a vertex buffer and a staging
  buffer. `Painter::begin_frame` waits for the slot's fence; nothing else
  ever blocks on the GPU.
* The swapchain image is acquired with the slot's "image available"
  semaphore; rendering signals the image's "render finished" semaphore
  (one per swapchain image, since a presentation may still wait on it when
  the slot comes around), which the presentation waits for.
* `ERROR_OUT_OF_DATE_KHR` at acquire recreates the swapchain and retries
  once; `SUBOPTIMAL` or out-of-date at present recreates it before the next
  frame. When the surface has no fixed extent (Wayland), the window's
  drawable size is compared every frame. A zero-sized (minimized) window
  skips frames until it has an area again.
* `force` is ignored, as in the GL backend: every frame is fully drawn.

## Batching and vertices

`build_batches` (`backend::gpu`, shared with the GL backends and compiled
with any GPU feature) turns the display list into draws: consecutive
commands with the same primitive, texture, blend pair and clip become one
draw; strips are joined with degenerate triangles; odd line vertices and
too short commands are dropped; vertices use ES's 20-byte layout. The
frame's vertices are written into the slot's persistently mapped,
host-coherent vertex buffer, which grows to the next power of two when a
frame needs more and is otherwise reused: no allocation per frame after
warm-up (the scratch vectors are reused too). Pipeline, descriptor set and
scissor are only bound when they change.

## Pipelines

Vulkan 1.0 has no dynamic blend state, so blend factors are part of the
pipeline. Viewport and scissor are dynamic. The pipelines ES needs are
created with the painter (`PREWARM`): default alpha blending for each
shader and primitive, and `ComponentList`'s selector bar, an inverting
`ONE_MINUS_DST_COLOR, ZERO` rectangle followed by an additive `ONE, ONE`
one[^es-componentlist]. Any other pair is created on first use and cached.
The color write mask excludes alpha: the framebuffer's alpha stays 1,
which is what the software backend assumes for `DST_ALPHA` factors.

## Shaders

| File | GLES20 equivalent |
|---|---|
| `es.vert` | ES's vertex shader; `u_mvp` is a push constant |
| `es_rgba.frag` | ES's fragment shader: `texture(u_tex, v_tex) * v_col` |
| `es_alpha.frag` | alpha textures are `R8` images: `vec4(v_col.rgb, v_col.a * texture(u_tex, v_tex).r)` (ES: `GL_LUMINANCE_ALPHA` white + alpha) |
| `es_color.frag` | `bindTexture(0)` (white texture): `v_col` |
| `effect.vert`, `effect.frag` | not in ES: Batocera's `grayscale`, `negative` and `scanlines` screen shaders in the software renderer's fixed point (see "Theme shaders") |

The `.spv` files are committed so builds need no shader compiler.
`scripts/build-shaders.sh` regenerates them with `glslc
--target-env=vulkan1.0` (validated with `spirv-val` when present). The
test `committed_spirv_matches_sources` recompiles the sources when `glslc`
is installed and fails if a committed binary is stale (ignoring the
generator word, which records the compiler version);
`committed_spirv_is_vulkan_1_0` checks the SPIR-V header without `glslc`.

## Textures

* A texture gets its image, view, memory (device-local when available)
  and descriptor set the first time a command draws it. Its
  `GpuHandle` is `VkTexture(Rc<Slot>)`: an index into the painter's slot
  table plus the painter's id.
* Uploads are copied into the slot's staging buffer and recorded before
  the render pass, with one barrier batch before and one after the copies.
  A new image is transitioned from `UNDEFINED` (its whole content is
  written). A refreshed image (glyphs added to a font atlas) only gets the
  rectangle changed since its last upload (`Texture::dirty_rect`, the
  bounding box of the `Texture::update` calls), copied tightly packed to
  that offset; it is transitioned from `SHADER_READ_ONLY_OPTIMAL` (its
  other texels are kept) after the fragment shader stage of earlier
  submissions, so a frame still in flight finishes sampling first.
* Formats: alpha textures stay one byte per texel (`R8_UNORM`). RGBA
  `0xAARRGGBB` words are `b, g, r, a` bytes on little-endian hosts and are
  copied as they are into `B8G8R8A8_UNORM` images; otherwise they are
  converted into `R8G8B8A8_UNORM` bytes straight into the staging buffer.
* Four samplers (min filter × wrap), all with magnification `NEAREST`, as
  ES sets `GL_TEXTURE_MAG_FILTER` to `GL_NEAREST`; minification `LINEAR`
  when the texture is `linear`, else `NEAREST`; `REPEAT` or
  `CLAMP_TO_EDGE`. No mipmaps. `maxLod` is 0.25: with 0, Vulkan clamps
  the level of detail to 0 and every lookup counts as magnified, losing
  the linear minification of an unmipmapped GL texture[^vk-spec].
  Two more (wrap only) filter `LINEAR` both ways for Batocera's rendering
  (`batocera` themes, draws marked `smooth`): a texture gets a second
  descriptor set pointing at one of them the first time it is drawn so
  (none with ES's rendering), freed with the texture; see the
  [theme rendering notes](/porting/batocera-theme-rendering.md),
  "Batocera's rendering".
* Descriptor sets come from pools of 64 created with
  `FREE_DESCRIPTOR_SET`, added when all are full; freed sets are reused.
* Dropping the last `Texture` reference drops the `Slot`, which pushes
  its index on the painter's graveyard (never touching Vulkan). At the
  start of frame `n` the graveyard is stamped `n`; entries stamped before
  `n` are destroyed then, when frames up to `n - 2` are known complete, so
  no frame in flight can still sample them.
* Empty textures or textures larger than `maxImageDimension2D` get an
  invalid slot: their draws are skipped and an error is logged once.
* Staging buffers grow on demand and are released when larger than 4 MiB
  once their frame is done (a large image is uploaded once).
* Once a new image's texels are copied into the staging buffer, the RAM
  copy of file images and font atlases is dropped
  (`Texture::on_uploaded`, as in the GL 2.1 backend, see its notes). The
  updates of a released atlas are queued one rectangle each
  (`Texture::take_pending`), each with its own staging offset and copy.
  If the staging buffer can't be allocated, the textures of the frame
  lose their image; a released one is then created again from its
  restorer (the file read or every glyph rendered again; out of memory
  only).

## Theme shaders (Batocera)

Batocera themes' pointwise `screenshader` effects and the menu background
`fadeShader`, rendered on the software renderer by
`renderer::effects`[^theme-rendering], give the same pixels here
(`vulkan/effects.rs`):

* `set_screen_effects` keeps the frame's effect regions. After the frame's
  render pass, in the same command buffer, each region in order (clipped
  to the screen, placed in the window) is copied from the swapchain image
  into a sampled copy image (`vkCmdCopyImage`; the copy image has the
  swapchain's format and grows to the largest region), then a second
  render pass, compatible with the painter's (same framebuffers and
  dependencies, `LOAD` instead of `CLEAR`, render area and scissor on the
  region), draws a quad over the region with `effect.frag`: the texel is
  read with `texelFetch` at the pixel's offset in the region, the effect
  computed in the software renderer's fixed point (8-bit integers held in
  floats, weights written as exact binary fractions, factors as exact push
  constants), blending off, alpha not written. Barriers order the frame's
  color writes before the copy, the copy before the pass, and the previous
  frame's reads of the copy image (same queue) before the next copy. With
  32-bit float arithmetic the output equals the software renderer's
  effects bit for bit: measured on llvmpipe, Intel (anv) and NVIDIA. The
  scanline parity (screen rows from the bottom) comes from
  `gl_FragCoord` through a per-rotation affine map (`scanline_row`).
* Overlapping regions compound in order, as on the software renderer
  (each copy reads the result of the regions before). A region partly off
  the screen only changes the screen's pixels (the GL 2.1 backend clips to
  the window).
* The swapchain images need `TRANSFER_SRC`: the first `set_screen_effects`
  with effects recreates the swapchain with that usage (when the surface
  supports it; otherwise an error is logged once per swapchain and frames
  are shown without effects), and later swapchains keep it. Nothing else
  exists before a theme shows an effect: the render pass, pipeline,
  shaders, sampler, descriptor set and copy image are created by the first
  frame with effects and destroyed (after a device wait) when the effects
  are gone. RetroPie themes never call `set_screen_effects`. Cost while
  active: per region and drawn frame, two barrier batches, one image copy
  and one render pass drawing one quad, all on the GPU (no CPU pass, no
  wait); GPU memory: the copy image (3.7 MB for a 1280x720 region). A
  larger region later waits for the device once to replace the copy
  image. Unchanged frames are still skipped (a change of effects forces
  one redraw).
* `capture_shown` (the renderer's `capture_frame`) draws the display list
  on display again, without effects, into an offscreen image the size of
  the screen, unrotated (`capture_geometry`: the same pixels as the
  screen, since quarter turns map pixel centers exactly), through a render
  pass compatible with the painter's that leaves the image a color
  attachment, then copies it into a host-visible buffer, waits for that
  frame slot's fence and converts the bytes to `0xFFRRGGBB`
  (`B8G8R8A8`, `R8G8B8A8` and `A8B8G8R8` formats; another swapchain format,
  such as a 10-bit one, returns false and the menu background stays
  unblurred). It runs once when a menu opens over a Batocera theme with a
  menu `fadeShader`; the image, buffer, render pass and framebuffer are
  destroyed before it returns (two transient screen-sized allocations,
  3.7 MB each at 720p).
* Not rendered, as on the software renderer: `crt`, `pixelate`, region
  blurs and theme GLSL files.

## Lifecycle

ES destroys the window around game launches and recreates it. The backend
owns, in drop order: frame semaphores, painter, swapchain, surface, device,
instance, SDL window; `VulkanBackend::drop` first waits for the device to be
idle. `create()` works again after the drop. Texture handles left by a
previous painter are recognized by the painter id and recreated; their
slots go to the dead painter's (orphaned) graveyard.

The `ash` calls are `unsafe`; each block documents the invariant it
relies on (a live device, GPU work fenced). The push constants and the
vertex and float uploads are `bytemuck` byte views (`EffectConstants` and
`GpuVertex` are `Pod`), and a host buffer's mapped bytes are an empty
slice for an empty range (its pointer is null before the first
allocation).

# Output equivalence

What makes the pixels match the GL and software backends:

| Aspect | Software backend | GL backend | Vulkan backend |
|---|---|---|---|
| Pixel coverage | pixel centers, top-left rule | GL rasterization (pixel centers, top-left on all common drivers) | Vulkan rasterization (same) |
| Magnification | nearest (Batocera's rendering, `smooth` draws: `GL_LINEAR`) | `GL_NEAREST` (`smooth`: `GL_LINEAR`) | `NEAREST` (`smooth`: `LINEAR`) |
| Minification of `linear` textures | `GL_LINEAR` on the base level below 2 texels per pixel, box-filtered mip levels from 2 | `GL_LINEAR`, no mipmaps | `LINEAR`, no mipmaps |
| Blending | 8-bit fixed point, `glBlendFunc` factors, framebuffer alpha = 1 | `glBlendFunc` | pipeline blend state, alpha not written (stays 1) |
| Untextured draws | vertex color | color-only shader | color-only shader |
| Alpha textures | white + alpha | `GL_ALPHA` + shader | `R8` + shader |
| Rotation / offsets | rotated when presented (`window_to_screen`) | projection + viewport + scissor | same matrices, Y flipped, top-left framebuffer |
| Lines | Bresenham, both end points | `GL_LINES` (diamond exit: last pixel left out) | `LINE_LIST` (same as GL) |

Known, accepted differences:

* Rounding: the GPU blends and modulates in floating point and rounds
  once to 8 bits; the software backend rounds each 8-bit product and
  interpolates gradients with an 8-bit weight. Channels may differ by a
  couple of units (the tests accept 2).
* Line end points: the software backend draws the last pixel of a line,
  the GPU backends don't (ComponentGrid's separators[^es-componentgrid]).
* Linear minification: the same filter below 2 texels per pixel (the
  software backend's weights have 8 bits, like llvmpipe's); identical at
  exactly 2:1 (a 2x2 box average and a bilinear sample between four
  texels are the same); different above, where the software backend's
  mip levels are smoother than GL's and Vulkan's single-level bilinear
  filter. GL and Vulkan agree.

# Verification

Unit tests (no GPU): color conversion, blend factor mapping, viewport for
each rotation, projection + viewport placing every pixel center exactly
where `screen_rect_to_window` puts it (all rotations), depth range, scissor
(full-screen clip, placed clip for each rotation, clamping, empty), vertex
layout, batching (merges, splits on texture / blend / clip / primitive,
lines), pipeline keys, texture formats and sizes, texel conversion,
sampler indices, SPIR-V header and freshness, surface format / present
mode / extent / image count / composite alpha choice, device ranking,
queue family choice, memory type lookup, `SDL_WINDOW_VULKAN` flags.

Rendering tests (`vulkan/tests.rs`), run on every Vulkan device the
loader reports; skipped without a loader or device:

* `renders_like_the_software_backend_on_every_device`: display lists are
  recorded through the renderer API (`draw_rect`, `draw_triangle_strips`,
  `push_clip_rect`, `set_matrix`, `draw_lines`), drawn by the software
  backend and by the painter into an offscreen `B8G8R8A8_UNORM` image read
  back after the frame. Every window pixel is compared, for each
  `ScreenRotate` with screen offsets inside a larger window (black
  outside the screen area). Scenes: opaque and translucent rectangles,
  both gradient directions; RGBA textures 1:1, magnified, tinted, tiled
  with `REPEAT`, a 2:1 linear minification; glyphs from an alpha atlas;
  `ComponentList`'s inverting + additive selector over text, a multiply
  blend created on demand; nested clip rectangles; a rotated rectangle
  (generic triangle path); grid lines (end points excluded). It also
  checks the pipeline count (the 9 prewarmed + the multiply one) and that
  a repeated frame is identical.
* `atlas_updates_and_dropped_textures_follow_the_frames`: an alpha atlas
  updated between frames is refreshed; dropped textures are destroyed a
  few frames later; 150 textures (three descriptor pools) render and are
  all destroyed after being dropped.
* `textures_survive_a_backend_restart`: the same textures drawn by two
  successive painters (devices).
* `screen_effects_and_capture_match_the_software_backend_on_every_device`:
  six overlapping regions of every effect (two partly off the screen)
  over rectangles and textures, for each `ScreenRotate`: the GPU's frame
  with effects equals the software renderer's effects applied to the
  GPU's own clean frame exactly, and the software backend's frame with
  effects within 2 per channel; the next frame without effects is clean;
  nothing exists before the first effect; the copy image covers the
  largest region and is destroyed with the effects. Captures (rotations
  0 and 1) match the software frame within 2 and equal a frame drawn for
  the screen alone.
* `sdl_backend_presents_and_can_be_recreated`: the whole backend through
  `sdl::create` on SDL's `offscreen` video driver (SDL 3 based libSDL2
  provides Vulkan there through `VK_EXT_headless_surface`): swapchain,
  presentation with and without VSync, destruction and re-creation; screen
  effects (swapchain recreated copyable, a change of effects redraws, an
  unchanged frame is skipped) and a capture compared with the software
  frame.

The rendering tests create their instances with the Khronos validation
layer when it is installed and fail on any error-severity message (the
debug messenger counts them; tests print every message since they have no
logger). They hold a lock: creating and destroying instances from several
test threads at once crashed inside the Vulkan loader (1.4.363) while it
negotiated with the NVIDIA ICD; the backend itself only uses Vulkan from
the main thread.

## Results

Run in the worktree on 2026-10-31, with glslc (shaderc 2026.4),
spirv-val and the Khronos validation layer installed:

| Command | Result |
|---|---|
| `cargo fmt --check` | pass |
| `cargo build`, `cargo build --no-default-features` | pass |
| `cargo test` | pass |
| `cargo test --features vulkan` | pass (28 Vulkan tests); `core::settings::tests::load_backward_compatibility_and_bad_maps` failed once in one run and passed in the reruns (not related to this backend) |
| `cargo clippy --all-targets -- -D warnings` | pass |
| `cargo clippy --all-targets --features vulkan,gl -- -D warnings` | pass |
| `cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features` | pass (the feature is off there) |
| `scripts/test-arm.sh` | pass |

Devices the rendering tests ran on, every pixel within 2 per channel of
the software backend (the largest difference seen is 2), no validation
message, also with synchronization validation
(`VK_KHRONOS_VALIDATION_VALIDATE_SYNC=true`):

| Device | Driver |
|---|---|
| llvmpipe (LLVM 22.1.8, 256 bits) | Mesa lavapipe (CPU) |
| Intel Graphics (Arrow Lake) | Mesa anv 26.2.6 |
| NVIDIA RTX PRO 2000 Blackwell Laptop GPU | NVIDIA proprietary |

The SDL test ran through SDL 3.4's offscreen driver (libSDL2 2.32 is
sdl2-compat) on the best ranked device (the NVIDIA GPU).

Wave 6 (2026-11-05): with the shared `backend::gpu` helpers, partial
atlas uploads and the format choice, the 27 Vulkan tests pass on
llvmpipe, Intel (anv) and the NVIDIA GPU with the validation layer
enabled and no message (largest channel difference 2, unchanged), plus
`swapchain::tests::surface_format_avoids_srgb_encoding_and_other_color_spaces`,
`a_new_format_is_chosen_only_when_the_choice_changes` and
`regions_are_written_tightly_packed`. The painter replacement on a
format change is not exercised (it needs a surface whose formats
change).

Screen effects (2026-11-06): the effects test passes on llvmpipe, Intel
(anv) and the NVIDIA GPU with the validation layer enabled (also with
synchronization validation) and no message, the effects bit-identical to
the software renderer's on each device (frames within 2 of the software
backend, as above); the SDL test runs the effects and a capture through
a real swapchain on the NVIDIA GPU.

Not verified here: on-screen X11 / Wayland / KMS windows (window resize
and `SUBOPTIMAL` paths), a separate present queue family, big-endian hosts
(the `R8G8B8A8` conversion path is unit tested only), Raspberry Pi v3dv,
and frame timing.

# Performance notes

* Per frame: one fence wait (for the frame before the previous one), one
  vertex buffer write, one push constant, one draw per batch, state
  changes only when they differ, one submit and one present. Nothing is
  allocated once the vertex buffers and scratch vectors reached the
  frame's size.
* Texture uploads cost a staging copy plus a GPU copy, only for new
  textures and when an atlas changed; a frame with several glyph additions
  uploads the bounding rectangle of the new glyphs once (a few KB, where
  the whole 2048x512 atlas is 1 MB).
* Every texture has its own memory allocation (no sub-allocator), which
  keeps the code small; ES's `MaxVRAM` bounds the texture count,
  normally well under the 4096 allocations Vulkan guarantees.
* Pipelines are created up front for ES's blend pairs, so the first frames
  don't stall on pipeline compilation; there is no `VkPipelineCache`.
* Unchanged frames are skipped, as in the GL backends: when the frame's
  display list equals the previous one (`Backend::render_list`), that one
  was presented, nothing invalidated the window (`force`) and the
  swapchain needs no recreation (no pending `SUBOPTIMAL` /
  `OUT_OF_DATE`, no drawable size change), nothing is acquired, recorded
  or presented: the presentation engine keeps showing the last image.
  Every drawn frame is a whole repaint, so which swapchain image comes
  next never matters. A frame that could not be presented (minimized,
  out of date, error) is never followed by a skip. Not exercised by the
  offscreen tests (it needs a window and a swapchain); the GL backends'
  same logic is tested on real contexts.
* `Backend::last_swap`: `Swap::Unchanged` for a skipped or unpresented
  frame, `Swap::Synced` after a FIFO present (`VSync`: the acquire and
  the frame fences pace the loop, as ES's swap does), `Swap::Presented`
  after a mailbox or immediate one (`VSync` off), which the main loop
  paces at the refresh rate (`present_swap`, unit tested).

# Open issues

* Vulkan portability (MoltenVK) would need `VK_KHR_portability_enumeration`
  and is not attempted.

[^es-renderer]: ES `Renderer.cpp`
[^es-gles20]: ES `Renderer_GLES20.cpp`
[^es-componentlist]: ES `ComponentList.cpp`
[^es-componentgrid]: ES `ComponentGrid.cpp`
[^vk-spec]: Vulkan 1.0 specification
[^ash]: ash 0.38
[^sdl-vulkan]: SDL `SDL_vulkan.h`
[^theme-rendering]: Batocera theme rendering notes
