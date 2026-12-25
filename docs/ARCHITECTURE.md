---
type: Architecture
title: MiSTerStation architecture and porting rules
description: How EmulationStation's C++ structure maps to Rust in MiSTerStation, and the rules every port follows.
tags: [architecture, porting, rendering, ownership]
status: stable
sources:
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: main-mister
    resource: https://github.com/MiSTer-devel/Main_MiSTer
    title: Main_MiSTer
  - id: okf
    resource: https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/a1a9aa5d954a24e75389cf54f73d9aefd8b824cb/okf/SPEC.md
    title: Open Knowledge Format v0.2
---

# MiSTerStation architecture and porting rules

MiSTerStation is a **1:1 Rust port of EmulationStation** (RetroPie
fork, `github.com/RetroPie/EmulationStation`, commit `d9efd746`)[^es]. It
looks and behaves like ES; its code may be organized differently, because
only what can be observed matters to a user, a theme or a file. On top of ES
it adds Batocera's features and the MiSTer's system settings
([features](features.md)). It runs in two modes:

* **EmulationStation replacement**: reads the same `~/.emulationstation`
  files (`es_systems.cfg`, `es_settings.cfg`, `es_input.cfg`, `gamelist.xml`,
  themes, collections) and launches emulators through `<command>` exactly
  like ES.
* **MiSTer FPGA frontend**: same UI, but games launch MiSTer cores (MGL /
  `load_core` through `/dev/MiSTer_cmd`), see `src/app/mister/`.

The program is named MiSTerStation everywhere the user reads it. What other
programs rely on keeps ES's names: the `~/.emulationstation` folder, the
setting names, the file formats and the arguments of the event scripts.

## Target constraints

The primary target is the **Terasic DE10-Nano** running MiSTer Linux:
dual Cortex-A9 @ 800 MHz (NEON), ~500 MB of RAM usable by Linux (shared with
Main_MiSTer), SD card / USB storage, **no GPU**. Other targets (Raspberry Pi,
PCs) have a GPU and use SDL2 + OpenGL like ES.

Consequences for every module:

* No per-frame allocation or work in hot paths that ES does not do; never
  add work ES doesn't do. Cache what ES caches; keep ES's lazy/async loading.
* Keep memory bounded: honor `MaxVRAM`, free what ES frees, don't duplicate
  buffers. Alpha textures are 1 byte/texel.
* I/O on SD cards is slow: never re-read or re-stat files ES doesn't.
* The measured costs of the board and the budgets are in
  [performance](performance.md).
* Prefer `std` and small pure-Rust crates; any C dependency must be behind a
  feature flag and must cross-compile for `armv7-unknown-linux-musleabihf`
  (`cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features --features mister-linux-update,music,ffmpeg`).
  Exceptions, bundled and statically linked because ES needs them: FreeType
  (exact glyph metrics drive ES's layout; vendored in `third_party/freetype`
  with backported security fixes) and `ring` (scraper TLS).

## Layout: one ES file = one Rust file

| ES | Rust |
|---|---|
| `es-core/src/Foo.cpp/.h` | `src/core/foo.rs` |
| `es-core/src/components/FooComponent.*` | `src/core/components/foo_component.rs` |
| `es-core/src/resources/*`, `utils/*`, `guis/*`, `animations/*` | same subfolder under `src/core/` |
| `es-core/src/renderers/*` | `src/core/renderer/` (display list + `software` / GL backends) |
| `es-app/src/...` | `src/app/...` (same structure) |
| `es-app/src/main.cpp` | `src/app/es_main.rs` |
| SDL2 (window, events, joysticks) | `src/core/backend/` (fbdev+evdev, SDL2, desktop window, GL) |
| — (new) | `src/app/mister/`: MiSTer integration |

A file that ports an ES file says which one. Port **every** function of that
file, in the same order, keeping ES's comments. Names become snake_case
(`getHelpPrompts` → `get_help_prompts`, `mCursor` → `cursor`). Overloads get
a suffix (`set_position` / `set_position_v`).

This layout is where a port starts, because it makes the review against
ES easy. It is not binding afterwards: modules may be refactored,
factorized, split or merged when the observable behavior stays identical
(rule 1). A module that moved away from it says in its header and porting
notes which ES code it covers.

## Porting rules

1. **Behavior first.** What can be observed is identical to ES: rendered
   pixels, input handling, timings, files read and written, launched
   commands, settings, log messages; same constants, defaults and edge
   cases. The control flow and the code structure may differ when that
   behavior stays identical (the reference tests are the safety net, and
   the theme sweep checks rendering changes screen by screen). Do not "improve" behavior. **ES bugs are fixed, not copied**: a crash, hang, undefined
   behavior, leak, data loss or corruption, or a result contradicting
   ES's own intent is fixed the smallest way, marked
   `// ES bug fixed: ...`, listed under "ES bugs fixed" in the area's
   porting notes and classified as a documented deviation in the
   reference tests. **ES quirks are kept**: deliberate or harmless
   behavior that users, themes or files rely on is marked
   `// ES quirk: ...` and listed in the porting notes.
2. **More performant**: fewer allocations, copies, reads and redraws are
   welcome, and so are different algorithms or data structures (dirty
   regions, caches, other containers) when the output stays identical;
   each is documented in the porting notes with its measured cost.
3. Errors: where ES logs and returns `bool`/empty, do the same
   (`log::error!` + return). Use `Result` only for new APIs (platform layer).
4. Logging: `LOG(LogError) << a << b` → `log::error!("{a}{b}")` (same text).
   `LogWarning` → `warn!`, `LogInfo` → `info!`, `LogDebug` → `debug!`.
5. XML (pugixml in ES): read with `core::utils::pugixml`, a port of ES's
   pugixml 1.15 parser (`XmlDocument::load_file`, `XmlParseResult::
   description()` for ES's error texts), never with a conforming XML
   parser: ES's files rely on what pugixml accepts. Modify and write with
   `core::utils::xml_writer::Document` (loaded through the same parser,
   saved like pugixml's `save_file` default: tab indentation).
6. Strings: ES manipulates UTF-8 byte cursors (`Utils::String::nextCursor`
   etc.); keep byte offsets, use `core::utils::string_util`.
7. Tests: each module gets unit tests for its observable behavior (port
   ES's behavior into characterization tests). `cargo test`,
   `cargo clippy --all-targets -- -D warnings`, `cargo build
   --no-default-features` must pass.
8. Porting notes: each area writes `docs/porting/<area>.md` with the API
   mapping table, deliberate differences, ES bugs fixed, preserved quirks
   and verification.

## Unsafe policy

`unsafe` is kept to what cannot be written without it, as small as
possible, and confined. Before any `unsafe`, safe std, a safe API of a
dependency already in the tree or a safe redesign is used; a speed-up
written with `unsafe` stays only when measured faster than its safe
version on the DE10-Nano; the amount only goes down (a new block, unsafe
function or impl, or allow-listed file says why in its commit and gets
its unsafe reviewed). The rules:

* **Denied everywhere** (`[lints.rust] unsafe_code = "deny"` in
  `Cargo.toml`, also for `tests/` and `build.rs`). A module that needs
  it starts with `#![allow(unsafe_code)]` and is on the allow list of
  `tests/unsafe_allowlist.rs`, with the number of `unsafe` keywords it
  holds (blocks, `unsafe fn`, `unsafe impl`, `unsafe extern`, pointer
  types, test code included; macro expansions not seen). The test fails
  when a file outside the list allows or contains unsafe code, when a
  listed file holds more `unsafe` than its number (new unsafe code), and
  when it holds fewer (the number is lowered in the same change) or none
  (it leaves the list): the counts only go down. Adding a file, or
  raising a number, needs a reviewed reason.
* **Where it is allowed**: the FFI modules (libVLC
  `video_vlc_component/ffi.rs`, libCEC `cec_input.rs` and
  `cec_input/libcec.rs`, FreeType `resources/font/ft.rs`, the FFmpeg shim
  `video/ffmpeg_sys.rs`, the libc time functions `utils/time_util.rs`),
  the GPU backends (`backend/gl*.rs`, `backend/vulkan/**`) and SDL
  (`backend/sdl.rs`, the one SDL audio device `audio/sdl.rs`),
  `core::sys` (the system calls `rustix` cannot make safely: `poll` over
  raw descriptors, `ioctl`, `mmap`, `sigaction`, `system()`, `pre_exec`,
  `adjtimex`), the measurement allocator (`perf_stats.rs`, feature
  `perf-stats`, never shipped), the `Send` of a loaded system's `Rc`
  graph (`app/system_data.rs`), a measured speed shortcut
  (`renderer/software.rs`'s texel gather: the columns of a quad checked
  once against the texture's width by `CheckedCols`, then gathered
  without a bounds check per texel), and the software renderer's two
  speed-ups for the DE10-Nano:
  * **its two-thread frame** (`renderer/software.rs`): the `Sync` of a
    frame's job (`RenderJob`) and the `Send` of the helper thread's
    pointer to it (`JobPtr`), and both threads' reads of the textures'
    texels, mip levels and alpha runs through `RefCell::as_ptr`, without
    a borrow. Sound because the textures are written only on the main
    thread, between frames and in the `prepare` pass before the bands
    are drawn, never while a band is; drawing clones no `Rc`, and
    `Helper::run` waits for the helper before the job's borrows end,
    unwinding included.
  * **its NEON row kernels** (`renderer/software/simd.rs`): `asm!`
    loops (the 32-bit ARM NEON intrinsics are unstable), compiled only
    for ARMv7 with NEON (`cfg(neon_asm)`), each one bit for bit its
    scalar twin (tested on ARM under `scripts/test-arm.sh`), and safe
    functions taking slices (their lengths asserted once per row; the
    `GL_LINEAR` windows' reach in a texel row measured when they are
    filled).

  Test modules that call an FFI callback or compare with the C library
  allow it in the test module only.
* **Everything else is safe code**: system calls through `rustix` (pure
  Rust, direct system calls) or the safe functions of `core::sys`, plain
  data through `bytemuck` (`Pod` structures with their padding spelled
  out), C-locale numbers through `core::utils::c_num`.
* **Rules for an unsafe block**: one `// SAFETY:` comment saying why each
  precondition holds (clippy's `undocumented_unsafe_blocks` denies a block
  without one); an `unsafe fn` documents its contract in `# Safety`
  (`missing_safety_doc`) and its body uses `unsafe` blocks
  (`unsafe_op_in_unsafe_fn`). A safe function is sound for every input: a
  precondition it cannot check makes it an `unsafe fn` (no safe helper
  takes a raw pointer or an arbitrary `ioctl` request). `core::sys` and
  the small FFI modules also deny `clippy::multiple_unsafe_ops_per_block`
  (one operation per block, each with its reason); the GL and Vulkan
  backends allow several, their blocks being command sequences under one
  invariant (a current context, a live device). The GL backend's context
  is a `CurrentGl` token, made current once and never unbound: the
  helpers taking it (shader programs, screen effects) are safe functions.
* **Kernel structures** are `repr(C)` `Pod` types defined in `core::sys`
  next to the one function per `ioctl` request that uses them; the
  private helpers assert the size and direction the request number
  encodes. A structure with a pointer the kernel follows is built inside
  `core::sys` from a slice.
* **Speed shortcuts** (`get_unchecked`) stay only where a measurement
  shows the checked version costs more than about 1 %, behind a safe type
  that checks the invariant once outside the loop (`CheckedCols`: the
  columns of a quad, then the length of each row).

## Language and commits

* All code, comments, documentation and commit messages are in English.
* Every markdown document follows OKF v0.2[^okf]; see the documentation
  rules in `CLAUDE.md` at the repository root.
* Every commit follows [Conventional Commits](https://www.conventionalcommits.org):
  `<type>(<scope>): <description>`, with `type` among `feat`, `fix`,
  `perf`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`, and a scope
  naming the area (`core/utils`, `backend`, `renderer`, `mister`,
  `app/views`, ...). Keep commits small and focused.

## Ownership model (how ES's pointer graph maps to Rust)

ES is a graph of raw pointers (`Window*` everywhere, `mParent`, `delete
this`, lambdas capturing `this`, singletons). The mapping:

| ES | Rust |
|---|---|
| `class X : public GuiComponent` | `struct X { base: GuiComponentBase, ... }` + `impl GuiComponent for X` (`src/core/gui_component.rs`) |
| member component `T mFoo;` + `addChild(&mFoo)` | field `foo: Rc<RefCell<T>>`, and `base.add_child(foo.clone())` |
| `std::shared_ptr<GuiComponent>` / `std::shared_ptr<T>` | `ComponentRef` (`Rc<RefCell<dyn GuiComponent>>`) / `Rc<RefCell<T>>` |
| `std::make_shared<T>(...)` | `gui_component::make(T::new(...))` |
| `dynamic_cast<T*>(c)` | `c.borrow().as_any().downcast_ref::<T>()` |
| `Window* mWindow` / `mWindow->pushGui(x)` | no field; `window::push_gui(x)` (thread-local singleton, `src/core/window.rs`) |
| `delete this` (a GUI on the window stack) | `window::remove_gui(self.id())`; the GUI is dropped after the current event; put destructor logic in `Drop` |
| an override chaining to `GuiComponent::input` / `onShow` / `onHide` / `setOpacity` | `self.base.input_children(config, input)`, `show_children()`, `hide_children()`, `set_children_opacity(opacity)` (the base's children in order) |
| `getParent()->getSize()` | `self.base().parent_size_or_screen()` (shared size cell) |
| `updateHelpPrompts()` | `self.update_help_prompts()` (window refreshes the top GUI's prompts after dispatch) |
| singletons (`Settings::getInstance()`, `InputManager::getInstance()`, `ViewController::get()`, `CollectionSystemManager::get()`, `SystemData::sSystemVector`, ...) | thread-local state behind module-level functions or `X::get()` returning an `Rc`; keep `RefCell` borrows short and never hold one across a call into other components |
| calling an object that is already mutably borrowed up the stack (typically `ViewController::get()->goToNextGameList()` from a gamelist view, which the VC is dispatching to) | `window::defer(move || ...)`: runs right after the current event is handled. `ViewController` offers a helper that runs immediately when possible and defers otherwise |
| `std::function<void()>` callback | `Box<dyn FnMut()>` (or `Rc<dyn Fn()>` when copied); capture `Rc`/`Weak` clones of the state it touches, never `&mut self` |
| lambda capturing `this` to call `this->method()` | capture a `Weak<RefCell<Self>>` when `Self` is shared and not borrowed at call time; otherwise restructure through `window::defer` or shared `Rc<Cell<_>>` fields |
| animations writing `this->mFoo` / `Transform4x4f&` / `float&` | the animated fields are `Rc<Cell<_>>` captured by the `LambdaAnimation` closure (`src/core/animations.rs`) |
| `FileData*`, `SystemData*` | `FileDataRef` / `SystemDataRef` (`Rc<...>` with interior mutability for what ES mutates; parent links are `Weak`) |
| `InputConfig*` | `&InputConfig`; `InputConfig` uses interior mutability, owned as `Rc<InputConfig>` by the input manager |
| `Renderer::drawRect(...)`, `Renderer::setMatrix(...)` | `renderer::draw_rect(...)`, `renderer::set_matrix(...)` (`src/core/renderer/mod.rs`, global like ES) |
| `Renderer::getScreenWidth()` | `renderer::get_screen_width()` |
| GL texture id (`unsigned int`) | `TextureRef` (`Rc<Texture>`); `bindTexture(0)` is `bind_texture(None)` |
| `Settings::getInstance()->getBool("X")` | `settings::get_bool("X")` |
| `Utils::FileSystem::exists(p)` / `Utils::String::toLower(s)` | `file_system_util::exists(p)` / `string_util::to_lower(s)` |
| SDL events / keycodes / joysticks | `core::backend::{Event, EventSource, keycodes}` (SDL numbering preserved) |

GUI dispatch: `window::input/update/render` clone the target GUI's `Rc`
and release all window borrows before calling it, so handlers may freely
call `window::*`, push or remove GUIs, including themselves.

## Rendering

`src/core/renderer/mod.rs` keeps ES's immediate-mode API but records a
display list; `swap_buffers()` hands it to the selected backend:

* `software`: CPU rasterizer. Only the screen area covered by draw commands
  that changed since the previous frame is repainted (ES redraws everything
  every frame; this makes a static menu free). How it works and why:
  [software renderer](porting/software-renderer.md) and
  [frames in motion](porting/software-renderer-motion.md). On a MiSTer
  running MiSTerStation's own menu core, the FPGA composes videos and large
  pictures under the UI and draws the frames of an animation
  (`src/app/mister/compositor/`, see the
  [compositor notes](porting/mister-fpga.md)).
* `gl` (feature): OpenGL 2.1 / GLES 2.0 through SDL2, like
  `Renderer_GL21` / `Renderer_GLES20`.
* `gl14` / `gles1` (features): fixed-function OpenGL 1.4 / OpenGL ES 1.0
  through SDL2, like `Renderer_GL14` / `Renderer_GLES10`.
* `vulkan` (feature): Vulkan through SDL2, an addition to ES producing the
  same pixels as the other backends.

The renderer is chosen at startup (`--renderer software|gl|gl-legacy|vulkan`, setting
`Renderer`), the platform with `--video fbdev|sdl|desktop` (setting
`VideoDriver`).

Texture conventions are GL's: row 0 is the first row uploaded, `v = 0`
samples it, images are stored bottom-up exactly as ES stores them (FreeImage
order), magnification is nearest. Vertex colors are ES colors
`0xRRGGBBAA`.

## Reference sources

Read-only checkouts for porting (do not modify):

* ES: `target/ref/es`, a clone of
  `https://github.com/RetroPie/EmulationStation` at
  `d9efd746a983a382d9fe031b5336317455dd0d4d`
* Main_MiSTer: `target/ref/main`, a clone of
  `https://github.com/MiSTer-devel/Main_MiSTer`

[^es]: EmulationStation (RetroPie fork)
[^okf]: Open Knowledge Format v0.2
