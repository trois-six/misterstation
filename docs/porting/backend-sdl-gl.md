---
type: Porting Notes
title: "Platform backend: SDL2 window/input and OpenGL renderer"
description: How the SDL2 platform layer and the OpenGL 2.1 / GLES 2.0 renderer backend map onto EmulationStation's Renderer, Renderer_GL21/GLES20 and SDL usage, with deviations and verification.
tags: [porting, backend, sdl2, opengl, gles, renderer, input]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T20:03:00Z }
sources:
  - id: es-renderer
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp
    title: ES Renderer.cpp (createWindow, init, pushClipRect)
  - id: es-gl21
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL21.cpp
    title: ES Renderer_GL21.cpp
  - id: es-gles20
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GLES20.cpp
    title: ES Renderer_GLES20.cpp
  - id: es-gles10
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GLES10.cpp
    title: ES Renderer_GLES10.cpp
  - id: es-transform
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/math/Transform4x4f.cpp
    title: ES Transform4x4f.cpp (orthoProjection, rotate, translate)
  - id: es-input
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp
    title: ES InputManager.cpp
  - id: es-main
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp
    title: ES main.cpp (event loop)
  - id: es-filedata
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp
    title: ES FileData.cpp (launchGame deinit/init sequence)
  - id: sdl-mouse
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/events/SDL_mouse.c
    title: SDL 2.26.4 SDL_mouse.c (SDL_ShowCursor)
  - id: sdl-core
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/SDL.c
    title: SDL 2.26.4 SDL.c (SDL_Quit)
  - id: sdl-video
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/video/SDL_video.c
    title: SDL 2.26.4 SDL_video.c (SDL_VideoInit)
  - id: rust-sdl2
    resource: https://github.com/Rust-SDL2/rust-sdl2/blob/v0.38.0/src/sdl2/sdl.rs
    title: rust-sdl2 0.38 sdl.rs (Sdl / EventPump lifetime)
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
  - id: glx-create-context
    resource: https://registry.khronos.org/OpenGL/extensions/ARB/GLX_ARB_create_context.txt
    title: GLX_ARB_create_context(_profile) specification
---

# Scope

| Rust file | Feature | Ports |
|---|---|---|
| `src/core/backend/sdl.rs` | `sdl` | SDL calls of `Renderer::createWindow` / `destroyWindow` / `init`[^es-renderer], `setIcon`, the SDL side of `InputManager`[^es-input] and the `main.cpp` event loop[^es-main]; software presentation through the SDL window surface |
| `src/core/backend/gl.rs` | `gl` (implies `sdl`) | `Renderer_GL21`[^es-gl21] / `Renderer_GLES20`[^es-gles20] |
| `src/core/backend/gl/screen_effects.rs` | `gl` | Batocera's screen shaders and the frame read-back for the menu background (not in ES, see "Theme shaders") |
| `src/core/backend/gpu.rs` | any GPU feature | shared with the legacy GL and Vulkan backends: ES's vertex layout (`GpuVertex`), batching (`build_batches`), texel conversions, the gathering of a partial upload, and the projection / viewport of `Renderer::init`[^es-renderer] and `setScissor` |

Cargo features:

| Feature | Effect |
|---|---|
| `sdl` | `dep:sdl2`, links the system `libSDL2` (as RetroPie images ship it) |
| `sdl-bundled` | `sdl` + `sdl2/bundled` + `sdl2/static-link`: builds the SDL 2.26.4 sources shipped in `sdl2-sys` with CMake and links statically |
| `gl` | `sdl` + `dep:glow`: OpenGL 2.1 context, like `USE_OPENGL_21` |
| `gles` | `gl` with an OpenGL ES 2.0 context, like `USE_OPENGLES_20` |

`.cargo/config.toml` sets `CMAKE_POLICY_VERSION_MINIMUM=3.5` in `[env]`:
CMake 4 refuses SDL 2.26's `cmake_minimum_required(VERSION 3.0)`
otherwise. Only CMake reads that variable.

See the [architecture overview](/ARCHITECTURE.md) for how backends plug
into the display-list renderer.

# API mapping

## Window and context (`sdl.rs`, `gl.rs`)

| ES | Rust |
|---|---|
| `SDL_Init(SDL_INIT_VIDEO)` + "Creating window..." log | `SdlDisplay::open`: `sdl2::init()` + `sdl.video()` |
| `initialCursorState = (SDL_ShowCursor(0) != 0)` | `mouse.is_cursor_showing()` then `show_cursor(false)`; `SDL_ShowCursor` returns the previous state[^sdl-mouse] |
| `MonitorID` out of range → display 0 | `display_index` |
| `SDL_GetDesktopDisplayMode`; `WindowWidth/Height`, `ScreenWidth/Height`, `ScreenOffsetX/Y`, `ScreenRotate` defaults | `compute_geometry` (0 means desktop mode for the window, window size for the screen) |
| `setupWindow()` (GL attributes) | `gl::setup_window`: GL21 = profile `CORE`, 2.1; GLES20 = profile `ES`, 2.0; RGB 8/8/8, depth 24, double buffer, accelerated visual |
| window flags `Windowed` / `FullscreenBorderless` / `SDL_WINDOW_FULLSCREEN` \| `getWindowFlags()` | `window_flags` (`SDL_WINDOW_OPENGL` only for the GL renderer) |
| `SDL_CreateWindow("EmulationStation", SDL_WINDOWPOS_UNDEFINED_DISPLAY(i), ...)` | the title `MiSTerStation` (the owner's decision: what the user sees names MiSTerStation; window rules match the application id, from the binary's name, as Batocera's labwc rule `identifier="emulationstation"`, not the title), same position mask (`0x1FFF0000 \| display`); the development window (`desktop_window.rs`) has the same title |
| (ES keeps the size it asked for) | **ES bug fixed**: `fit_geometry` takes the size of the window SDL created when the window manager gave another one (GNOME shrinks a `--windowed` window as large as the desktop to its work area): the window and, unless set, the screen follow it, with a warning `Window created at WxH instead of WxH`. ES drew a frame of the asked size, so only its top-left part showed and dialogs were off-center and cut. Not covered by the reference tests (no window there) |
| `createContext()` + GL vendor/renderer/version/extension logs | `GlBackend::new`: `gl_create_context`, `gl_make_current`, `glow::Context::from_loader_function`, same log lines |
| `setIcon()` (`:/window_icon_256.png`) | `SdlDisplay::set_icon`: `resource_manager::get_file_data`, `image_io::load_from_memory_rgba32` and `flip_pixels_vert`, as ES (no icon when the file cannot be read); the file is MiSTerStation's 256x256 icon (`assets/brand/misterstation.png`) in place of ES's (the owner's decision) |
| `setSwapInterval()`: 1, then -1, else warn | `gpu::set_swap_interval` (shared with the fixed-function backends), same fallback and message |
| `Renderer::init` viewport switch | `gpu::viewport`, applied once with `to_gl_rect` (`setViewport`) |
| `Renderer::init` projection (`orthoProjection` + `rotate` + `translate`)[^es-transform] | `gpu::projection` (column-major MVP) |
| first `swapBuffers()` in `init` | `GlBackend::new` renders an empty frame |
| `destroyContext` / `SDL_DestroyWindow` / `SDL_ShowCursor(initial)` / `SDL_Quit` | drop order of `GlBackend` (`_context` before `display`), `SdlDisplay::drop`; `SDL_Quit` when the last `sdl2` handle is dropped |

## Drawing (`gl.rs`)

| ES | Rust |
|---|---|
| `convertColor` (`0xRRGGBBAA` → `0xAABBGGRR`) | `convert_color` → bytes `[r, g, b, a]` (endian independent) |
| `convertBlendFactor` | `convert_blend_factor` |
| `setupShaders` (GLES20) | `build_program` ×3; vertex shader identical; fragment shaders: ES's (RGBA), alpha, color-only |
| `setupVertexBuffer` + per-draw `glVertexAttribPointer` | one buffer, attribute pointers set once (locations bound to 0/1/2 before link) |
| per-draw `glBufferData` + `glDrawArrays` | one `glBufferData` per frame + one `glDrawArrays` per batch (`build_batches`) |
| `createTexture` (WRAP repeat/clamp, MIN linear/nearest, MAG nearest) | `GlBackend::bind_texture`, lazily on first use, same parameters |
| `updateTexture` (`glTexSubImage2D`) | `glTexSubImage2D` of `Texture::dirty_rect()` (the texels updated since the last upload) when `Texture::version()` changed |
| `destroyTexture` | `GlName::drop` queues the name; `collect_garbage` deletes it at the next frame |
| `bindTexture(0)` (white texture) | color-only shader, no texture bound |
| `setMatrix` (modelview) | applied on the CPU by `renderer::record`; vertices arrive in screen space |
| `pushClipRect` rotation + `setScissor` | `Geometry::screen_rect_to_window` (`renderer`, shared by every backend, `fbdev` included) + `gpu::to_gl_rect` in `gpu::scissor`; disabled when the clip is the full screen |
| `drawLines` / `drawTriangleStrips` | `GL_LINES` / `GL_TRIANGLE_STRIP` batches |
| `swapBuffers`: `SDL_GL_SwapWindow` + `glClear(COLOR \| DEPTH)` | `render`: clear (scissor off), draw, `gl_swap_window` |

## Input (`sdl.rs`)

| ES | Rust (`SdlEvents`, `EventSource`) |
|---|---|
| `SDL_SetHint(SDL_HINT_JOYSTICK_HIDAPI, "0")`, `SDL_InitSubSystem(SDL_INIT_JOYSTICK)`, `SDL_JoystickEventState(SDL_ENABLE)` | `SdlEvents::new` |
| `SDL_PollEvent` / `SDL_WaitEventTimeout` | `poll_event` / `wait_event_timeout` via `map_event` |
| `SDL_NumJoysticks` | `num_joysticks` |
| `SDL_JoystickOpen`, `InstanceID`, `GetGUIDString`, `Name`, `NumAxes`, `GetVendor`, `GetProduct` | `open_joystick` → `JoystickInfo` (vendor/product through `SDL_JoystickFromInstanceID`) |
| `SDL_JoystickClose` | `close_joystick` |
| `SDL_JoystickGetDeviceInstanceID` (not called by ES: the input manager uses it to leave an open pad alone, an ES bug fixed) | `joystick_instance_id` |
| `SDL_JoystickGetAxis` | `joystick_axis` |
| `SDL_GetModState` | `mod_state` (`SDL_Keymod` bits) |
| `SDL_StartTextInput` / `SDL_StopTextInput` | `set_text_input` |
| `InputManager::deinit` (`SDL_JoystickEventState(SDL_DISABLE)`, `SDL_QuitSubSystem(SDL_INIT_JOYSTICK)`) before a launch[^es-filedata] | `shutdown`: closes joysticks, drops the joystick subsystem, event pump and SDL handle |

`InputManager::init`'s `SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS,
BackgroundJoystickInput ? "1" : "0")` is set from
`VideoConfig::background_joystick_input` before the joystick subsystem
starts.

Event mapping (`map_event`): `SDL_QUIT`, `SDL_KEYDOWN` (keycode + repeat),
`SDL_KEYUP`, `SDL_TEXTINPUT`, `SDL_JOYAXISMOTION`, `SDL_JOYBUTTONDOWN/UP`,
`SDL_JOYHATMOTION` (SDL hat bits), `SDL_JOYDEVICEADDED` (device index),
`SDL_JOYDEVICEREMOVED` (instance id). Keycodes are SDL keycodes; an
unknown key (`SDLK_UNKNOWN`) maps to 0. Every other SDL event (mouse,
window, audio device...) becomes `Event::Other`: `InputManager` ignores
it, but it ends `SDL_WaitEventTimeout` and resets the power-saver timer
in the main loop like in ES.

Batocera's refresh event (work posted to the UI thread by a worker) is an
`SDL_USEREVENT` pushed from the posting thread through `sdl2`'s
`EventSender` (a safe, thread-safe `SDL_PushEvent`), kept in a static by
`SdlEvents::new`.

# Design decisions

## Batching

* The whole display list is converted into one `Vec<GpuVertex>` (ES's
  20-byte `Vertex` layout) and uploaded with a single `glBufferData`
  (`GL_STREAM_DRAW`) per frame.
* Consecutive commands with the same primitive, texture (`Rc::ptr_eq`),
  blend factors and clip rectangle form one batch. Triangle strips are
  joined with two degenerate vertices (last of the previous strip, first of
  the next); face culling is never enabled, so the winding flip is
  harmless. Lines are concatenated; an odd trailing line vertex is dropped,
  as `GL_LINES` ignores it. Strips with fewer than 3 vertices and lines
  with fewer than 2 draw nothing and are skipped.
* Program, bound texture, blend function and scissor are cached
  (`StateCache`) and only set when they change.
* The vertex layout and the batching live in `backend::gpu`, shared with
  the [legacy GL](/porting/backend-gl-legacy.md) and
  [Vulkan](/porting/backend-vulkan.md) backends (one implementation, one
  set of tests).

## Textures

* Filters: ES's (`GL_LINEAR` minification for images, `GL_NEAREST` for
  font atlases, `GL_NEAREST` magnification); with Batocera's rendering
  (`batocera` themes), draws marked `smooth` use `GL_LINEAR` both ways.
  The GL name remembers which kind it has and two `glTexParameteri` calls
  switch it when a draw needs the other (never with ES's rendering); see
  the [theme rendering notes](/porting/batocera-theme-rendering.md),
  "Batocera's rendering".
* RGBA texels are `0xAARRGGBB` words in RAM:
  * desktop GL: `GL_BGRA` + `GL_UNSIGNED_INT_8_8_8_8_REV`, uploaded as-is;
  * GLES with `GL_EXT_texture_format_BGRA8888` on little-endian:
    `GL_BGRA_EXT` + `GL_UNSIGNED_BYTE`, uploaded as-is;
  * plain GLES 2.0: converted to RGBA bytes in a reused scratch buffer
    (released when larger than 4 MiB).
* Alpha textures stay one byte per texel (`GL_ALPHA`), see deviations.
* Refreshes are partial, as ES's `updateTexture`: `Texture::update`
  records the bounding rectangle of the texels it changed
  (`Texture::dirty_rect`, reset when a backend stores its handle), and
  the backend uploads only that rectangle with one `glTexSubImage2D`.
  GLES 2.0 has no `GL_UNPACK_ROW_LENGTH`, so a rectangle narrower than the
  texture is first gathered into a reused scratch buffer
  (`gpu::gather_region`); whole rows are uploaded straight from the
  texels. A font atlas growing by a word of new glyphs uploads a strip
  of a few KB instead of the whole 2048x512 atlas (1 MB). The software
  renderer ignores the rectangle (its `Texture` behavior is unchanged).
  Measured with the wave 6 harness (`MS_FEATURES=sdl,gl`, `perf-stats`
  builds log their upload counters when the backend is dropped): the
  `metadata-editor` scenario (typing a name on the on-screen keyboard)
  refreshes an atlas once, 3,193 bytes uploaded instead of 1,048,576; the
  `idle`, `menu`, `system-scroll`, `gamelist-*` and `large-gamelist`
  scenarios add no glyph after an atlas is first drawn (their names use
  glyphs already there), so they upload the same bytes as before. On a
  Raspberry Pi, where the driver copies (and on VideoCore IV tiles) every
  uploaded texel on the CPU, a whole atlas costs a few milliseconds per
  refresh; the rectangle costs microseconds. Cost: 16 bytes per
  `Texture`, one rectangle union per `Texture::update`.
* The `GpuHandle` stored in a `Texture` is `GlTexture(Rc<GlName>)`. When
  the version changes, the handle is replaced by a clone sharing the same
  `GlName`, so the GL texture is not deleted. `GlName::drop` only pushes
  the name onto the backend's queue (`Rc<RefCell<Vec<_>>>`): it never
  needs the GL context.
* No RAM copy once on the GPU: after a texture's first (whole) upload
  the backend calls `Texture::on_uploaded`, which drops the texels kept
  in RAM when the texture's owner allows it
  (`Texture::set_release_after_upload`): the images of files
  (`TextureData::upload_and_bind`, as Batocera's `uploadAndBind` deletes
  `mDataRGBA`) and the font atlases (ES keeps them in VRAM only). Their
  owners rebuild them after an unload (`Window::deinit` before a game:
  the file is read again, the glyphs rendered again), so they never need
  a second whole upload. Updates of a released texture (glyphs added to
  an atlas) are kept as small packed rectangles (`Texture::take_pending`)
  and uploaded with one `glTexSubImage2D` each, as ES's `updateTexture`
  of each glyph. Textures whose texels are read back (baked effects),
  given in memory, captured or computed keep their RAM copy. The
  `MaxVRAM` accounting (`Texture::mem_usage`, `getVRAMUsage`) still
  counts the GPU's copy. The software renderer never calls
  `on_uploaded`: its texels are its texture. See the
  [resources notes](/porting/core-resources.md), "GPU memory".
* Each backend instance has an id; a handle created by another backend
  (the platform is recreated after a game) is ignored and the texture is
  uploaded again (from its RAM copy: a released texture is rebuilt by its
  owner before that; one that was not gets its texels from its restorer,
  the file read or the glyphs rendered again, and is uploaded transparent
  with an error logged without one). The stale name goes to the old backend's (orphaned)
  queue and is never deleted in the new context.
* The queue is drained at the start of each frame, and the bound-texture
  cache is reset then, since GL may recycle the names.

## Shaders

* `FRAGMENT_HEADER` wraps the precision statement in `#ifdef GL_ES` so the
  same sources compile as GLSL 1.10 (desktop GL 2.1) and GLSL ES 1.00.
* Three programs share the vertex shader and attribute locations:
  `texture2D * v_col` (ES's, RGBA textures), `vec4(v_col.rgb, v_col.a *
  texture2D.a)` (alpha textures) and `v_col` (no texture). The MVP and
  `u_tex = 0` are set once at startup since the projection never changes.

## Theme shaders (Batocera)

Batocera themes' pointwise `screenshader` effects and the menu background
`fadeShader`, rendered on the software renderer by
`renderer::effects`[^theme-rendering], give the same pixels here
(`gl/screen_effects.rs`):

* `set_screen_effects` keeps the frame's effect regions. After the
  display list is drawn, each region in order is copied from the back
  buffer into a texture (`glCopyTexSubImage2D`, one RGB texture grown to
  the largest region) and drawn back over itself through the effect's
  fragment shader (`grayscale`, `negative`, `scanlines`), blending off.
  The shaders compute in the software renderer's fixed point on 8-bit
  integers held in floats, with weights written as exact binary fractions
  and factors passed as exact uniforms, so with 32-bit fragment arithmetic
  the output is bit-identical to the software renderer's present
  (measured: Mesa llvmpipe with GL 2.1 and GLES 2.0, NVIDIA with GL);
  NVIDIA's GLES driver computes some products at 16 bits despite `highp`
  and is off by one unit at most there; the scanline parity
  (screen rows from the bottom) comes from `gl_FragCoord` through a
  per-rotation affine map (`scanline_row`).
* The programs and the copy texture are created when a theme first shows
  an effect and deleted when the effects are gone: nothing for RetroPie
  themes (the renderer never calls `set_screen_effects` for them). Cost
  while active: one copy and one quad per region in each drawn frame;
  unchanged frames are still skipped (a change of effects forces one
  redraw).
* `capture_shown` (the renderer's `capture_frame`) draws the display list
  on display again into the back buffer, without effects (the software
  renderer's frame is clean of them too), reads the screen area back
  (`glReadPixels`) and turns it into the screen's top-down `0xFFRRGGBB`
  pixels, undoing `ScreenRotate` (`readback_to_screen`). It runs once
  when a menu opens over a Batocera theme with a menu `fadeShader`
  (`MenuBackgroundShader`); it needs no framebuffer object (GL 2.1 has
  none in core) and costs two transient screen-sized buffers (3.7 MB each
  at 720p). The back buffer it leaves is never shown: the next frame is
  either skipped (no swap) or drawn whole.
* Not rendered, as on the software renderer: `crt`, `pixelate`, region
  blurs and theme GLSL files (`ScreenEffect::from_shader` returns `None`).
  The legacy GL and Vulkan backends render the same effects and read
  their frame back too (see their notes).
* An effect region is clipped to the screen before it is placed in the
  window (`region_gl_rect`), as the software renderer clips it: a
  `negative` region crossing the screen edge left the black window border
  around a smaller screen inverted (white) before this fix.

## Software renderer over SDL

* `WindowSurface` implements `software::Surface`: it gets the window
  surface, copies the dirty rectangle (rotated and offset by
  `ScreenRotate` / `ScreenOffsetX/Y` through `window_to_screen`, the
  inverse of the clip-rectangle transform), and calls
  `SDL_UpdateWindowSurfaceRects` on it.
* `ARGB8888` and `RGB888` (XRGB) surfaces get plain row copies; any other
  format goes through `SDL_ConvertPixels`. The rows are copied between
  bounds-checked slices (the locked surface viewed once as `h * pitch`
  bytes), and the source of `SDL_ConvertPixels` is checked to hold the
  rows it reads.
* The whole window is cleared once at creation, since the software backend
  only repaints the screen area.
* `SDL_WINDOWEVENT` exposed/restored/resized calls `renderer::invalidate()`
  so the next software frame repaints everything.
* The window surface does not wait for the vertical blank
  (`Surface::synced` is false): the main loop paces these frames itself,
  at the refresh rate of SDL's desktop display mode
  (`SdlDisplay::refresh_rate`, `Platform::refresh_rate`; 60 Hz when SDL
  reports 0), see [the main loop's frame pacing](/porting/app-main.md).

## Unsafe code

The GL calls go through `glow`, whose functions are `unsafe` (they need a
current context). Every texture upload asserts that its slice holds the
`w * h` texels GL reads (`UNPACK_ALIGNMENT` is 1), and `gather_region`
refuses a region past the texture's texels instead of returning fewer
texels than the upload reads. Byte views of vertices and texels are
`bytemuck` casts (`GpuVertex` is `Pod`).

## Lifecycle

* `sdl2` reference-counts SDL: `SDL_Quit` runs when both the backend
  (`renderer::deinit()`) and the event source (`shutdown()` or drop) are
  gone. `create` may then be called again.
* `sdl2` allows only one `EventPump` at a time[^rust-sdl2], so the previous
  event source must be shut down or dropped before calling `create` again.
* `GlBackend::drop` makes its own context current before deleting its
  programs, buffer and queued textures, so it never touches another
  backend's context.

## Unchanged frames

ES redraws and swaps every frame, even when nothing moves. The GL
backend gets the frame's display list and the previous one
(`Backend::render_list`) and skips a frame entirely, no draw and no
swap, when:

* the two lists are equal (same commands, texture objects at the same
  versions, blend factors, clip rectangles and vertices: the frame would
  draw the same pixels);
* the previous frame was swapped in by this backend (`shown`);
* nothing invalidated the window since (`force`: `renderer::invalidate()`
  on `SDL_WINDOWEVENT` exposed, restored, size changed and resized, a new
  backend after a game, `Renderer::init`).

Every frame that is drawn is a whole repaint (clear, then every command),
so the stale back buffer (with double buffering it holds the frame before
last) never shows: skipping a swap only keeps the identical front buffer
on display. Textures dropped meanwhile are still deleted on skipped
frames. A skipped frame reports `Swap::Unchanged`, so the main loop paces
it (one wait per refresh period, ended early by input).

`Backend::last_swap` follows the swap interval set by `setSwapInterval`:
`Swap::Synced` when `VSync` was asked for and accepted (the swap waits
for the vertical blank and paces the loop, as in ES), `Swap::Presented`
when `VSync` is off or the driver refused it, so the main loop paces
those frames too instead of spinning at the GPU's speed (ES spins
there).

Cost and gain, measured with the wave 6 harness (`MS_FEATURES=sdl,gl`,
llvmpipe in Xvfb, which has no vertical blank: the "before" swaps
reported `Swap::Synced` without waiting, so the loop spun):

| Scenario / phase | Before: frames drawn per second, CPU | After |
|---|---|---|
| `idle` / idle (system view) | 172 full redraws, 57 % | 62 loop iterations, 0 redraws, 0.8 % |
| `gamelist-detailed` / list-idle | 44 full redraws, 78 % | 62 iterations, 4 redraws (the list's own animation), 2.7 % |
| `menu` / menu-idle | 50 full redraws, 92 % | 62 iterations, 0 redraws, 1.0 % |

The comparison itself is the software renderer's (see
[the native backend notes](/porting/backend-native.md), "Display list
and dirty area"): a few microseconds per frame, against a full repaint
and swap. On a Raspberry Pi, paced by `VSync`, a static screen no longer
costs a GPU frame and a swap every refresh period.

# Deviations from ES

| Area | ES | Here | Why |
|---|---|---|---|
| Alpha textures (GLES20) | expanded to `GL_LUMINANCE_ALPHA` (2 bytes/texel, white + alpha) | `GL_ALPHA` (1 byte/texel) + alpha fragment shader | half the GPU memory and upload bandwidth for font atlases, no per-upload expansion; same output |
| Untextured draws | 1x1 white texture sampled | color-only shader | saves a texture fetch per fragment (fill rate on Pi-class GPUs); `white * c == c` |
| Fragment precision | `precision highp float;` unconditionally | `highp` if `GL_FRAGMENT_PRECISION_HIGH`, else `mediump`; nothing on desktop GL | GLSL 1.10 rejects precision qualifiers; GLES only guarantees `highp` in fragment shaders with that macro |
| GL 2.1 renderer | fixed-function pipeline (`glVertexPointer`, matrix stack) | the GLES20 shaders on a 2.1 context | one code path; identical output |
| Draw calls | one `glBufferData` + `glDrawArrays` per draw | one upload per frame, one draw per batch | performance on Raspberry-Pi-class GPUs |
| Unchanged frames | redrawn and swapped every frame | neither drawn nor swapped when the display list equals the one on display and the window was not invalidated | GPU and CPU time on static screens; same pixels on screen |
| Loop pacing without `VSync` | none: the loop spins | the main loop waits one refresh period per frame (`Swap::Presented`) | a core and the GPU freed; frame rate capped at the refresh rate |
| `updateTexture` | sub-upload of each glyph's rectangle, immediately | one sub-upload of the bounding rectangle of the updates, at the next frame that uses the texture | the display list records the texture's version; several glyph additions in a frame cost one upload |
| Texture deletion | `glDeleteTextures` immediately | deferred to the next frame | `Texture` may be dropped without a current context |
| Projection | `sinf`/`cosf` of 90°/180°/270° (residues around 1e-8) | exact quarter-turn coefficients | same pixels |
| CEC user events | `SDL_RegisterEvents(2)` for CEC buttons | not mapped | CEC input is outside this backend's event model |
| Cursor restore order | context, window, `SDL_ShowCursor`, `SDL_Quit` | `SDL_ShowCursor` runs just before the window is destroyed | Rust drop order; no visible effect |

Behaviors kept on purpose:

* The GL21 path requests a "core" 2.1 profile like ES; profiles only exist
  from GL 3.2, so drivers return a legacy 2.1+ context[^glx-create-context].
* NPOT textures with `GL_REPEAT` on GLES 2.0 without `OES_texture_npot` are
  incomplete (sample black), exactly as in ES[^es-gles20].
* Text input is not stopped at startup: SDL starts it by default when the
  video subsystem initializes[^sdl-video], which ES relies on for its
  `SDL_IsTextInputActive()` backspace handling[^es-input].
* Every frame the GL backend draws is a whole repaint, like ES's; frames
  that would draw what the window already shows are skipped (see
  "Unchanged frames" under the design decisions).
* The fixed-function renderers (`Renderer_GL14` and `Renderer_GLES10`[^es-gles10])
  are a separate backend, see [the legacy OpenGL notes](/porting/backend-gl-legacy.md).

# Verification

Commands run in the worktree on 2026-10-31:

| Command | Result |
|---|---|
| `cargo build`, `cargo build --no-default-features` | pass |
| `cargo check --features gl`, `cargo check --features gles` | pass (system `libSDL2` isn't needed to check) |
| `cargo test` | pass (the backend tests need SDL linked, see below) |
| `cargo test --features gl,sdl-bundled` / `--features gles,sdl-bundled` | 40 passed, including 24 backend tests |
| `cargo clippy --all-targets --features <default\|sdl\|gl\|gles\|gl,sdl-bundled\|gles,sdl-bundled> -- -D warnings` | no finding in `sdl.rs` / `gl.rs`; two pre-existing findings elsewhere (`core/window.rs` dead fields, `core/utils/thread_pool.rs` `new_without_default`) fail the default run |

There is no system `libSDL2` on the development machine, so the tests link
the bundled static SDL 2.26.4 (`sdl-bundled`). With only `gl` / `gles`,
`cargo test` can't link.

Unit tests (no GPU needed):

* `sdl.rs`: `MonitorID` fallback, geometry defaults, window flags,
  clip-rectangle transform against ES's `pushClipRect` formulas for each
  `ScreenRotate`, `window_to_screen` as its inverse, clockwise rotation,
  keyboard / text / quit / joystick / hat / device event mapping, ignored
  events and repaint detection, `SDL_Keymod` bit values, the window icon
  read through `ResourceManager` (`--features sdl`).
* `gl.rs`: `convertColor` equivalence, blend factors, viewport against
  `Renderer::init` for each rotation, projection + viewport placing every
  pixel where the clip transform puts it (all rotations), the rotation-0
  matrix against `orthoProjection`, scissor conversion, `GpuVertex` layout
  (20 bytes, ES order), strip merging with degenerate joins, batch splits
  on texture / blend / clip / primitive changes, line concatenation and
  odd-vertex handling, ARGB→RGBA conversion.

Integration tests (feature `sdl-bundled`, serialized by a lock since SDL
may only be initialized from one thread at a time; `SDL_Quit` clears
hints[^sdl-core], so the video driver hint is set before every init):

* `software_frames_reach_the_window_surface`: SDL `dummy` driver; a 4x3
  frame presented with offsets for each `ScreenRotate`, every pixel checked
  in the window surface, outside area black.
* `create_opens_display_and_input_and_can_be_recreated`: `create()` twice
  on the `dummy` driver, geometry from the dummy desktop mode (1024x768),
  event source calls, `shutdown()`, recreation after `SDL_Quit`.
* `renders_through_an_offscreen_context`: SDL `offscreen` driver (EGL);
  draws through `GlBackend` and reads the back buffer. It checks an
  untextured quad, an alpha-texture quad tinted by the vertex color, the
  scissor, re-upload after `Texture::update`, RGBA uploads through the
  context's path and through the forced GLES conversion path, and deferred
  deletion. On this machine it ran on a real GPU: desktop GL 4.6
  (`BgraRev` path) with `gl` and OpenGL ES 3.2 (`BgraExt` path) with
  `gles`. It skips itself, with a message, when no EGL display is
  available.

Wave 6 (2026-11-05), with the system `libSDL2` (sdl2-compat over SDL 3)
and its `offscreen` driver, on the NVIDIA GPU and on Mesa llvmpipe
(`__EGL_VENDOR_LIBRARY_FILENAMES=.../50_mesa.json`), with `gl` and
`gles`:

* `gl::screen_effects::tests::effects_and_capture_match_the_software_renderer`:
  for each `ScreenRotate`, five overlapping effect regions (grayscale with
  and without `colorize`, negative and scanlines with saturations) over
  flat colors and a nearest-sampled image: every window pixel equals the
  software renderer's presented frame (difference 0 on llvmpipe with
  `gl` and `gles` and on NVIDIA with `gl`, 1 on NVIDIA with `gles`, the
  test's bound); the frame read back
  equals the software renderer's clean frame; unchanged frames are still
  skipped, changed effects are not, and the GL objects are deleted with
  the last effect.
* Pure helpers: scanline parity and read-back orientation against
  `screen_rect_to_window` for every pixel and rotation, region placement,
  quad texture coordinates, effect parameters.
* `renders_through_an_offscreen_context` (`sdl-bundled`): partial atlas
  uploads keep the other texels.
* `renderer::tests::updates_are_tracked_until_a_gpu_handle_is_set`,
  `gpu::tests::regions_gather_like_a_row_by_row_copy`.

Not verified here: the system-`libSDL2` link on a RetroPie image, the
KMS/DRM video driver (not compiled into the bundled SDL on this machine),
on-screen X11/Wayland windows (the tests use `dummy` and `offscreen`),
real joysticks (GUID strings, vendor/product), and frame timing on a
Raspberry Pi.

[^es-renderer]: ES `Renderer.cpp`
[^es-gl21]: ES `Renderer_GL21.cpp`
[^es-gles20]: ES `Renderer_GLES20.cpp`
[^es-gles10]: ES `Renderer_GLES10.cpp`
[^es-transform]: ES `Transform4x4f.cpp`
[^es-input]: ES `InputManager.cpp`
[^es-main]: ES `main.cpp`
[^es-filedata]: ES `FileData.cpp`
[^sdl-mouse]: SDL `SDL_mouse.c`
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^sdl-core]: SDL `SDL.c`
[^sdl-video]: SDL `SDL_video.c`
[^rust-sdl2]: rust-sdl2 `sdl.rs`
[^glx-create-context]: `GLX_ARB_create_context` specification
