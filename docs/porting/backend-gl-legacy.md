---
type: Porting Notes
title: "Platform backend: fixed-function OpenGL 1.4 / OpenGL ES 1.0 renderer"
description: "How the renderer for old OpenGL 1.4 and OpenGL ES 1.0 drivers maps onto EmulationStation's Renderer_GL14 and Renderer_GLES10, how it is selected and where it differs."
tags: [porting, backend, opengl, gles, fixed-function, renderer]
status: draft
sources:
  - id: es-gl14
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL14.cpp
    title: ES Renderer_GL14.cpp
  - id: es-gles10
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GLES10.cpp
    title: ES Renderer_GLES10.cpp
  - id: es-renderer
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp
    title: ES Renderer.cpp (createWindow, init)
  - id: es-cmake
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/CMakeLists.txt
    title: ES CMakeLists.txt (GLSystem, USE_GL21, USE_GLES1)
  - id: glx-create-context
    resource: https://registry.khronos.org/OpenGL/extensions/ARB/GLX_ARB_create_context.txt
    title: GLX_ARB_create_context(_profile) specification
  - id: egl-create-context
    resource: https://registry.khronos.org/EGL/extensions/KHR/EGL_KHR_create_context.txt
    title: EGL_KHR_create_context specification
  - id: bgra8888
    resource: https://registry.khronos.org/OpenGL/extensions/EXT/EXT_texture_format_BGRA8888.txt
    title: EXT_texture_format_BGRA8888 specification
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
---

# Scope

| Rust file | Feature | Ports |
|---|---|---|
| `src/core/backend/gl_legacy.rs` | `gl14` or `gles1` (both imply `sdl`) | `Renderer_GL14`[^es-gl14] / `Renderer_GLES10`[^es-gles10] |
| `src/core/backend/gpu.rs` | any GPU feature | shared with the GL 2.1 and Vulkan backends: ES's vertex layout, batching, texel conversions, partial-upload gathering, and the projection/viewport of `Renderer::init`[^es-renderer] and `setScissor` |
| `src/core/backend/gl_legacy/ffi.rs` | same | the GL 1.x / GLES 1 entry points those files call, loaded through `SDL_GL_GetProcAddress` |
| `src/core/backend/gl_legacy/effects.rs` | same | Batocera's screen effects and the frame read-back for the menu background (not in ES, see "Theme shaders") |
| `src/core/backend/sdl.rs` (`create`, `RendererKind::OpenGlLegacy` arm) | same | `Renderer::createWindow` with this renderer's `setupWindow` / `getWindowFlags` |

The window, input and shared geometry helpers are those of the SDL
backend, see the [SDL / OpenGL notes](backend-sdl-gl.md); the
display-list model is described in the
[architecture overview](../ARCHITECTURE.md).

# Renderer selection

ES picks exactly one renderer at compile time[^es-cmake]: "Desktop OpenGL"
gives `USE_OPENGL_14` unless `USE_GL21`, "Embedded OpenGL" gives
`USE_OPENGLES_20` unless `USE_GLES1`, which gives `USE_OPENGLES_10`. The
two legacy files are identical apart from the `#if` guard, the GL header
and two context attributes.

| Build | Context requested | ES equivalent |
|---|---|---|
| `--features gl14` | profile `CORE`, version 1.4 | `USE_OPENGL_14` |
| `--features gles1` | profile `ES`, version 1.0 | `USE_OPENGLES_10` |
| `--features gl14,gles1` | profile `ES`, version 1.0 (`gles1` wins) | — |

`gles1` winning mirrors `gles` winning over `gl` for the GL 2.1 / GLES 2.0
backend. The choice is the compile-time constant `gl_legacy::GLES`.
At run time the backend is used for `RendererKind::OpenGlLegacy`; it
coexists with the `gl` backend (`RendererKind::OpenGl`) in the same
binary. Without either feature, `OpenGlLegacy` returns
"legacy OpenGL renderer not compiled in (features `gl14` / `gles1`)".

No library is linked: SDL loads `libGL` (or `libGLESv1_CM` for an ES 1.x
context) when the `SDL_WINDOW_OPENGL` window is created, and the 23 entry
points are fetched with `SDL_GL_GetProcAddress` after the context is made
current. A missing one fails backend creation with
"missing OpenGL function glXxx".

# API mapping

| ES (`Renderer_GL14` / `Renderer_GLES10`) | Rust (`gl_legacy`) |
|---|---|
| `GL_CHECK_ERROR` (`_DEBUG` builds) | `Gl::check`, run after each wrapped call when `debug_assertions` are on; same "GL error: ... failed with error code: ..." message (function name only, not the full call text) |
| `convertBlendFactor` | `convert_blend_factor` |
| `convertTextureType` | `convert_texture_type` |
| `convertColor` (`0xRRGGBBAA` → `0xAABBGGRR`) | `convert_color` → bytes `[r, g, b, a]` (endian independent) |
| `getWindowFlags` (`SDL_WINDOW_OPENGL`) | `SdlDisplay::open(config, true, ...)` |
| `setupWindow` | `setup_window`: profile/version per feature, RGB 8/8/8, depth 24, double buffer, accelerated visual |
| `createContext`: `SDL_GL_CreateContext` + `MakeCurrent`, vendor/renderer/version/NPOT logs | `GlLegacyBackend::new`, same log lines |
| `createContext`: 1x1 white texture (`RGBA`, nearest, repeat) | `white_texture`, created first as in ES |
| `createContext`: `glClearColor(0,0,0,1)`, `glEnable(GL_TEXTURE_2D)`, `glEnable(GL_BLEND)`, pack/unpack alignment 1, `glEnableClientState` vertex/texcoord/color | same calls, same order; the texture environment stays GL's default `GL_MODULATE`, as ES never sets it |
| `destroyContext` | drop order of `GlLegacyBackend` (`context` before `display`) |
| `createTexture`: `glGenTextures`, bind, `glTexParameterf` wrap repeat/clamp-to-edge, min linear/nearest, mag nearest, `glTexImage2D` | `create_texture`, lazily on a texture's first use |
| `destroyTexture` | `GlName::drop` queues the name; `collect_garbage` deletes it at the next frame |
| `updateTexture` (`glTexSubImage2D`, then rebinds the white texture) | whole-texture `glTexSubImage2D` when `Texture::version()` changed, at bind time |
| `bindTexture` (0 → white texture) | `bind_texture(None)` binds `white_texture` |
| `drawLines` / `drawTriangleStrips`: `glVertexPointer(2, GL_FLOAT)`, `glTexCoordPointer(2, GL_FLOAT)`, `glColorPointer(4, GL_UNSIGNED_BYTE)` with `sizeof(Vertex)` stride, `glBlendFunc`, `glDrawArrays` | `draw`: one client-side array per frame (`GpuVertex`, 20 bytes: offsets 0 / 8 / 16), pointers set once per frame, `glBlendFunc` when it changes, one `glDrawArrays` per batch |
| `setProjection` (`GL_PROJECTION` + `glLoadMatrixf`) | `set_projection(&projection(&geometry))`, once at init |
| `setMatrix` (rounded matrix into `GL_MODELVIEW`) | `set_matrix(&IDENTITY)` once; the renderer applies the rounded matrix on the CPU |
| `setViewport` (bottom-left origin) | `set_viewport` with `to_gl_rect`, once at init |
| `setScissor` (all-zero rect → disable) | `set_scissor(scissor(cmd.clip, &geometry))`; full-screen clip → disabled |
| `setSwapInterval` (`VSync`: 1, then -1, else warn; otherwise 0) | `gpu::set_swap_interval` (shared with the OpenGL 2.1 / ES 2.0 backend), same fallback and message |
| `swapBuffers`: `SDL_GL_SwapWindow` + `glClear(COLOR \| DEPTH)` | `render`: clear (scissor off) at the start of the frame, draw, `gl_swap_window` |
| `Renderer::init` viewport / projection switch on `ScreenRotate` and first `swapBuffers` | `viewport`, `projection`, then `render(&[], true)` in `new` |

# Design decisions

## Fixed-function state

* `GL_TEXTURE_2D` stays enabled, as in ES; untextured commands bind the
  white texture, so `GL_MODULATE` yields the vertex color.
* Alpha textures are `GL_ALPHA` like ES: under `GL_MODULATE` the fragment
  is `(Cv.rgb, Av * At)`, the same white-plus-alpha result as the GL 2.1
  backend's alpha shader.
* The model-view matrix is the identity: display-list vertices are already
  in screen space (`renderer::set_matrix` rounds like ES's `setMatrix`).

## Textures

* Filters: ES's; with Batocera's rendering (`batocera` themes), draws
  marked `smooth` use `GL_LINEAR` both ways, switched with two
  `glTexParameterf` calls only when a texture changes kind (never with
  ES's rendering); see the
  [theme rendering notes](batocera-theme-rendering.md),
  "Batocera's rendering".
* RGBA texels are `0xAARRGGBB` words in RAM:
  * desktop GL 1.4: `GL_BGRA` + `GL_UNSIGNED_INT_8_8_8_8_REV` (core since
    GL 1.2), uploaded as-is, internal format `GL_RGBA`;
  * GLES 1 with `GL_EXT_texture_format_BGRA8888`[^bgra8888] on
    little-endian: `GL_BGRA_EXT` + `GL_UNSIGNED_BYTE`, uploaded as-is;
  * plain GLES 1.0: converted to ES's RGBA bytes in a reused scratch
    buffer (released when larger than 4 MiB).
* Handle management mirrors the GL 2.1 backend: `GlLegacyTexture(Rc<GlName>)`
  in the `Texture`, a per-backend id so a handle from an earlier backend
  (after a game launch) is re-created, a per-backend deletion queue drained
  at the start of each frame. Both backends can be compiled together; the
  pure helpers they have in common are in `backend::gpu`.
* Refreshes upload only the rectangle changed since the last upload
  (`Texture::dirty_rect`) with one `glTexSubImage2D`, gathered into a
  scratch buffer when narrower than the texture (GLES 1 has no
  `GL_UNPACK_ROW_LENGTH`), see the GL 2.1 notes.
* After a texture's first upload the RAM copy of file images and font
  atlases is dropped (`Texture::on_uploaded`), and the updates of a
  released atlas are uploaded one rectangle each
  (`Texture::take_pending`), as in the GL 2.1 backend (see its notes).

## Batching

Same as the GL 2.1 backend: one vertex array per frame, consecutive
commands with the same primitive, texture, blend factors and clip merged
(strips joined with two degenerate vertices; face culling is never on),
lines concatenated with an odd trailing vertex dropped, empty commands
skipped, and the bound texture, blend function and scissor cached. With
client-side arrays the vertex data is not even copied to a buffer object:
the three pointers are set once per frame on the frame's array.

## Unchanged frames

As in the GL 2.1 backend (see its notes, "Unchanged frames"): a frame
whose display list equals the previous one, when that one was swapped in
and nothing invalidated the window, is neither drawn nor swapped and
reports `Swap::Unchanged`; queued texture deletions still run.
`setSwapInterval` reports whether `VSync` is on, and swaps report
`Swap::Synced` with it, `Swap::Presented` without.

## Theme shaders (Batocera)

Batocera themes' pointwise `screenshader` effects and the menu background
`fadeShader`, rendered on the software renderer by
`renderer::effects`[^theme-rendering], give the same pixels here
(`gl_legacy/effects.rs`). GL 1.x and GLES 1 have no shaders, and texture
combiners can't compute the effects' fixed point (no floor, no row parity
test), so the effects run on the CPU over a read-back:

* `set_screen_effects` keeps the frame's effect regions. After the
  display list is drawn, the bounding rectangle of the regions on the
  screen (`effect_area`) is read back once (`glReadPixels`, `GL_RGBA` /
  `GL_UNSIGNED_BYTE`, the pair GLES 1 always supports), turned into screen
  rows undoing `ScreenRotate` (`readback_to_screen`), and the software
  renderer's own `apply_row` runs on each row: every region in order,
  overlapping ones compounding, exactly as the software present. The rows
  are uploaded into a texture (BGRA words where the RGBA upload path
  allows, else converted to `r, g, b, a` bytes) drawn back as a screen
  quad through `Renderer::init`'s projection, nearest sampled one texel
  per pixel, blending (`ONE, ZERO`) and scissor off. The output equals
  the software renderer's effects applied to the frame bit for bit.
* The texture is a power of two per side unless the driver lists
  `GL_ARB_texture_non_power_of_two` or `GL_OES_texture_npot` (GLES 1.0 and
  GL 1.4 require powers of two), at most `GL_MAX_TEXTURE_SIZE`; a larger
  area is uploaded and drawn in tiles (`tiles`).
* The texture and the two buffers (read-back bytes, screen rows) are
  created by the first frame with effects and deleted when the effects
  are gone: nothing for RetroPie themes (the renderer never calls
  `set_screen_effects` for them). Cost while active, per drawn frame: one
  `glReadPixels` of the area (a pipeline stall), a CPU pass of a few
  operations per pixel and one texture upload of the area; memory: 8
  bytes per area pixel in RAM (7.4 MB for a 1280x720 area) plus the
  texture. Unchanged frames are still skipped (a change of effects forces
  one redraw).
* `capture_shown` (the renderer's `capture_frame`) draws the display list
  on display again into the back buffer, without effects, reads the
  screen area back and turns it into the screen's top-down `0xFFRRGGBB`
  pixels. It runs once when a menu opens over a Batocera theme with a
  menu `fadeShader`; two transient screen-sized buffers. The back buffer
  it leaves is never shown: the next frame is either skipped (no swap) or
  drawn whole.
* Not rendered, as on the software renderer: `crt`, `pixelate`, region
  blurs and theme GLSL files.

## Function table

`ffi::Gl` holds `unsafe extern "system" fn` pointers (`APIENTRY`) and
exposes safe methods: scalar calls are safe with the backend's context
current; calls taking memory take slices and check the length GL reads.
`draw_arrays` stays `unsafe` because it reads the client arrays recorded
earlier. The table is `!Send` (GL contexts are per thread). The screen
effects add `glReadPixels` (also used by the tests), `glGetIntegerv`
(`GL_MAX_TEXTURE_SIZE`) and `glTexImage2D` with `NULL` data.

`glPixelStorei` is only reachable through `set_byte_alignment()`, which
sets `GL_PACK_ALIGNMENT` and `GL_UNPACK_ALIGNMENT` to 1 as
`createContext` does: the length checks of the uploads and read-backs
count tightly packed rows, so no other alignment can be set from safe
code.

# Deviations from ES

| Area | ES | Here | Why |
|---|---|---|---|
| Draw calls | per draw: three `gl*Pointer`, `glBlendFunc`, `glDrawArrays` | pointers once per frame, blend when it changes, one `glDrawArrays` per batch | fewer driver calls on the GPU boards this targets; identical pixels |
| Unchanged frames | redrawn and swapped every frame | neither drawn nor swapped when the display list equals the one on display and the window was not invalidated (`force`), reported as `Swap::Unchanged` | GPU and CPU time on static screens; every drawn frame is a whole repaint, so the stale back buffer never shows |
| Loop pacing without `VSync` | none: the loop spins | swaps report `Swap::Presented` and the main loop waits one refresh period per frame | a core freed; same rules as the GL 2.1 backend |
| `setMatrix` per draw | rounded model-view loaded per draw | identity once; rounding and transform on the CPU | display-list design shared by every backend |
| `updateTexture` | sub-upload of each changed rectangle, then white texture rebound | one sub-upload of the bounding rectangle of the updates at the next frame using the texture, left bound | the display list records the texture's version; the rebind is undone by the following `bindTexture` in ES anyway |
| RGBA upload format | `GL_RGBA` bytes | `GL_BGRA` words where available (see above) | no per-upload conversion; same texels |
| Texture deletion | immediate `glDeleteTextures` | deferred to the next frame | `Texture` may be dropped without a current context |
| Projection | `sinf`/`cosf` of 90°/180°/270° (residues ~1e-8) | exact quarter-turn coefficients | same pixels |
| `GL_CHECK_ERROR` text | stringified call, e.g. `glEnable(GL_BLEND)` | function name, e.g. `glEnable` | no per-call string building |
| First `swapBuffers` in `init` | swap, then clear | clear, then swap | presents a defined (black) first frame; later frames are identical since the clear moved to the frame start |

Behaviors and quirks kept on purpose:

* ES quirk: `Renderer_GL14` requests a **core** 1.4 context. Profiles only
  exist from GL 3.2; below that the profile mask is ignored and drivers
  return a legacy context with the fixed-function
  pipeline[^glx-create-context][^egl-create-context]: Mesa returns
  "4.6 (Compatibility Profile)", NVIDIA "4.6.0".
* ES never sets the texture environment; `GL_MODULATE` (GL's default) is
  what makes white-texture and alpha-texture draws work.
* GLES 1.x requires power-of-two textures unless the driver exposes an NPOT
  extension; ES only logs `ARB_texture_non_power_of_two` and uploads NPOT
  textures anyway. Kept: on strict GLES 1 drivers NPOT images sample as
  incomplete textures, exactly as in ES.
* Every frame that is drawn is a whole repaint, like ES's.

# Checks against the software renderer

The tests draw the same display lists here and with the software backend
on a real context (SDL's `offscreen` driver) and compare every pixel, for
each `ScreenRotate`: channels differ by 1 at most, and the screen effects
are bit-identical. Debian's Mesa is built without GLES 1, so `gles1` needs
another driver (NVIDIA's gives "OpenGL ES 1.1").

[^es-gl14]: ES `Renderer_GL14.cpp`
[^es-gles10]: ES `Renderer_GLES10.cpp`
[^es-renderer]: ES `Renderer.cpp`
[^es-cmake]: ES `CMakeLists.txt`
[^glx-create-context]: `GLX_ARB_create_context` specification
[^egl-create-context]: `EGL_KHR_create_context` specification
[^bgra8888]: `EXT_texture_format_BGRA8888` specification
[^theme-rendering]: Batocera theme rendering notes
