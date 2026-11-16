---
type: Agent Instructions
title: MiSTerStation project rules
description: Mandatory rules for anyone, human or agent, working on MiSTerStation, a 1:1 Rust port of EmulationStation for emulators and MiSTer FPGA.
tags: [rules, porting, conventions]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T11:00:00Z }
sources:
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: okf
    resource: https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/a1a9aa5d954a24e75389cf54f73d9aefd8b824cb/okf/SPEC.md
    title: Open Knowledge Format v0.2
  - id: conventional-commits
    resource: https://www.conventionalcommits.org/en/v1.0.0/
    title: Conventional Commits 1.0.0
---

# Project

MiSTerStation is a **1:1 Rust port of EmulationStation** (RetroPie fork,
commit `d9efd746`)[^es]. Every feature, screen, setting, behavior and
quirk of ES must be reproduced. Nothing is simplified, skipped or
"improved" in behavior; the port must only be faster and lighter. The one
exception: **ES bugs are fixed, not copied** (see the porting rules). ES
is the reference for behavior, not for the shape of the code: the code
may be organized differently as long as what can be observed stays
identical.

On top of that 1:1 core, MiSTerStation adds **every feature of
Batocera's EmulationStation fork** (re-implemented from the behavior, not
copied), **with Batocera's behavior by default and no switch to turn it
off**, plus a native integration of MiSTer's Linux system side (network,
Bluetooth, controllers, updates including the Linux image...) so the user
never needs Main_MiSTer's menu or its scripts. Limits: ES's files stay
compatible (`es_systems.cfg`, `es_input.cfg`, `gamelist.xml`, collections,
settings), and RetroPie themes render exactly as in ES. Research and
decisions: `docs/research/batocera/`, `docs/research/mister-system.md`.

It runs in two modes, both first-class:

* **EmulationStation replacement**: same files as ES (`~/.emulationstation`:
  `es_systems.cfg`, `es_settings.cfg`, `es_input.cfg`, `gamelist.xml`,
  themes, collections), games launched through `<command>` like ES.
* **MiSTer FPGA frontend**: same UI, games launched as MiSTer cores (MGL /
  `load_core` via `/dev/MiSTer_cmd`), see `src/app/mister/`.

The renderer is selectable: **software** (CPU, no GPU) or **OpenGL /
GLES** through SDL2.

# Target constraints

Primary target: **Terasic DE10-Nano** under MiSTer Linux: dual Cortex-A9
@ 800 MHz (NEON), ~500 MB RAM shared with Main_MiSTer, SD/USB storage,
**no GPU**. Every change must respect tight CPU, RAM and I/O budgets: no
work ES doesn't do, no per-frame allocations in hot paths, bounded
memory (`MaxVRAM`), no extra file reads or stats, lazy/async loading kept.
Features added on top of ES (Batocera-style features, theme extensions,
MiSTer system integration) obey the same budgets, and are **free when
unused**: nothing loaded, parsed, allocated, polled or spawned until the
user enables or opens them; no background threads or timers of their
own while idle; event-driven (sockets, inotify, netlink) rather than
polling; the cost of each one measured on the DE10-Nano (or estimated
and recorded until then) in its notes. Also targeted: Raspberry Pi
(GLES renderer), equally constrained.
C dependencies only behind feature flags and only if they cross-compile
for ARMv7. Exceptions, built from bundled sources and statically linked
because ES cannot work without them: FreeType (text layout depends on its
exact glyph metrics) and `ring` (TLS for scrapers).

# Porting rules

The full rules, layout and ownership model are in
`docs/ARCHITECTURE.md`. Summary:

* **Behavior identical, structure free.** What must match ES is what can
  be observed: rendered pixels, input handling, timings, files read and
  written, launched commands, settings and log messages. The code may be
  refactored, factorized, split, merged or given other algorithms and
  data structures when that behavior stays identical; the reference
  tests (`tests/es_reference*`) stay green, and a change to rendering
  is checked with the theme sweep (`tools/theme-sweep`, see
  `docs/es-reference.md`).
* A new port starts from ES's file: one ES file = one Rust file
  (`es-core/src/Foo.cpp` → `src/core/foo.rs`, `es-app/...` →
  `src/app/...`), every function, in order, keeping ES's comments; names
  in snake_case. A module that later moves away from that layout says in
  its header and porting notes which ES code it covers.
* Same constants, defaults, edge cases and log messages.
* **ES bugs are fixed, not copied.** A bug is a crash, hang, undefined
  behavior, leak, data loss or corruption, or a result that contradicts
  ES's own intent (its comments, its option names, the behavior of the
  same feature elsewhere). Fix it the smallest way that gives the
  intended result, mark it `// ES bug fixed: ...`, list it under "ES bugs
  fixed" in the porting notes, and classify it as a documented deviation
  in the reference tests (`tests/es_reference*`).
* **ES quirks are kept**: deliberate or harmless behavior that users,
  themes or ES's files rely on (layout rounding, theme variable rules,
  sort orders, file formats, timings). Mark them `// ES quirk: ...` and
  list them in the porting notes. When unsure whether something is a bug
  or a quirk, ask.
* ES singletons and `Window*` become thread-local state behind module
  functions (`window::push_gui`, `settings::get_bool`,
  `renderer::draw_rect`); `delete this` is `window::remove_gui(self.id())`;
  calls into an object borrowed up the stack go through `window::defer`.
* Each ported module has unit tests characterizing ES's behavior, and
  porting notes in `docs/porting/<area>.md`.

ES reference checkout (read-only) for porting work: `target/ref/es`
(if missing, clone `https://github.com/RetroPie/EmulationStation` there
and check out `d9efd746a983a382d9fe031b5336317455dd0d4d`). Main_MiSTer:
`target/ref/main` (clone of `https://github.com/MiSTer-devel/Main_MiSTer`).

# Language

All code, comments, documentation, commit messages and any text written
into the repository are in **English**.

# Commits

Every commit follows **Conventional Commits 1.0.0**[^conventional-commits]:

```
<type>(<scope>): <description>

[optional body]
```

* `type`: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`,
  `ci`, `chore`, `revert`. Breaking changes use `!` or a
  `BREAKING CHANGE:` footer.
* `scope`: the area touched, e.g. `core`, `core/utils`, `renderer`,
  `backend`, `backend/gl`, `components`, `app/views`, `app/guis`,
  `scrapers`, `mister`, `docs`.
* Description in the imperative, lowercase, no trailing period. Keep
  commits small and focused.

# Documentation: OKF v0.2

Every markdown document in the repository follows the **Open Knowledge
Format v0.2**[^okf]. `docs/` is the OKF bundle root; markdown files
elsewhere follow the same concept-document rules, except `README.md`, the
GitHub landing page, which stays plain markdown (GitHub would render
frontmatter as a table) and points to `docs/` for the details.

* **Concept documents** (every `.md` except `index.md` and `log.md`) start
  with a YAML frontmatter block delimited by `---` lines, containing:
  * `type` (**required**, non-empty), e.g. `Architecture`,
    `Porting Notes`, `Integration Guide`, `Agent Instructions`,
    `Reference`, `Playbook`;
  * `title`, `description` (one sentence), `tags` (YAML list);
  * `status`: `draft`, `stable` or `deprecated`;
  * `generated: { by: <actor>, at: <ISO 8601 UTC datetime> }`, updated
    on every meaningful change;
  * `sources`: the material the document derives from, each entry
    `{ id, resource, title }` (ES files as
    `https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/<path>`);
  * `verified: { by: <actor>, at: <datetime> }` once someone checked it.
* **Actors**: `<producer>/<version>` for agents (e.g.
  `claude-code/claude-opus-5-5`), `human:<id>` for people,
  `process:<id>` for automation. Use `human:` for anything a person wrote
  or confirmed.
* **Body**: structural markdown (headings, lists, tables, fenced code).
  Attribute specific claims with footnotes keyed by a `sources[].id`
  (`...[^es]` + `[^es]: EmulationStation`).
* **Links** between documents are relative to the linking file (OKF's
  relative form), e.g. `[architecture](../ARCHITECTURE.md)` from
  `docs/porting/`: GitHub resolves a leading `/` from the repository
  root, not from `docs/`, so bundle-root links would break there.
* **`index.md`** (any directory): no frontmatter, except the bundle-root
  one which carries only `okf_version: "0.2"`. Body: `#` sections of
  `* [Title](link) - description` entries, using each document's
  `description`. Update the relevant `index.md` when adding a document.
* **`log.md`**: `# Directory Update Log`, then `## YYYY-MM-DD` sections,
  newest first, entries like `* **Update**: ...` / `* **Creation**: ...`.
  Add an entry for every documentation change.
* `index.md` and `log.md` are reserved names: never use them for other
  documents. Third-party texts that can't carry frontmatter (licenses) are
  kept as `.txt` files under `LICENSES/`.
* Conformance is enforced by `cargo test` (`tests/okf_docs.rs`).

# Build and verification

Every change must pass:

```sh
cargo fmt --check
cargo build
cargo build --no-default-features
cargo test
cargo clippy --all-targets -- -D warnings
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --features mister-linux-update,music,ffmpeg   # FFmpeg: scripts/build-ffmpeg-armv7.sh once
scripts/test-arm.sh   # the test suite as ARM binaries under qemu-arm
scripts/build-aarch64.sh   # Raspberry Pi / Batocera on Pi: gles,music,ffmpeg
scripts/test-aarch64.sh --features music,ffmpeg   # the tests under qemu-aarch64
```

* A change touching only `docs/` and markdown files (`README.md`...)
  compiles nothing and needs only `cargo test --test okf_docs`. Verification runs set `MISTERSTATION_GIT_SHA` (any value) so
  that a new commit alone recompiles nothing, see `docs/development.md`
  ("Checks").
* Tests touching process-wide state (settings, home path, `PowerSaver`...)
  take `crate::core::test_lock::lock()` first; test builds panic on any
  unguarded access, see `docs/development.md` ("Tests and global state").

Development machine packages (Debian): `pkg-config libsdl2-dev qemu-user
qemu-user-binfmt libc6-arm64-cross libvlc-dev libavcodec-dev
libavformat-dev libavutil-dev libswscale-dev libswresample-dev libcec-dev
dbus-daemon glslc spirv-tools vulkan-validationlayers cmake curl make
llvm`, plus, for the reference ES build: `libfreeimage-dev
libfreetype-dev libcurl4-openssl-dev rapidjson-dev libasound2-dev
libgl1-mesa-dev fonts-droid-fallback xvfb`, plus `cargo-zigbuild`, zig
(`python-zig`) and the Rust targets `armv7-unknown-linux-musleabihf` and
`aarch64-unknown-linux-gnu` (`rustup target add`).

Feature flags: `desktop` (dev window, default), `sdl` (SDL2 platform),
`gl` (OpenGL renderer), `gles` (OpenGL ES 2.0), and the others (`music`,
`ffmpeg`, `vlc`, `pdf`, `cec`, `vulkan`, `mister-linux-update`...) listed
in `docs/development.md` ("Feature flags").

# Workflow

Large porting work is split across parallel subagents working in git
worktrees on disjoint files, in dependency waves (base utilities →
resources/theme/input → components/data model → views/guis/main). Each
agent gets these rules; the integrator merges, checks commit messages and
documentation conformance, and runs the full verification above.

Never degrade the port or work around a dependency because a system
package is missing on the development machine: report the exact Debian
packages needed so they get installed.

[^es]: EmulationStation (RetroPie fork)
[^okf]: Open Knowledge Format v0.2
[^conventional-commits]: Conventional Commits 1.0.0
