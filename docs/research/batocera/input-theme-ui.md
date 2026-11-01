---
type: Research Report
title: "Batocera findings: input, themes and UI"
description: "Working notes behind the Batocera fork report for the input, themes and UI area, with quotes, commits and the checked-but-not-applicable lists."
tags: [research, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T09:00:00Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6a
    title: batocera-emulationstation at 703116c6a
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
---

# Batocera ES fixes vs RetroPie d9efd746: input, theme, window/GUI stack, UI components, views, menus, audio

Scope: InputManager, InputConfig, ThemeData, Window (input, GUI stack, screensaver), GuiComponent, animations,
HelpComponent/HelpStyle, AudioManager, Sound, VolumeControl, PowerSaver, es-core components, es-core guis,
es-app views and guis.

Method: `git log --no-merges 9d793dbbc..HEAD` on each file group in the Batocera clone, filtered on
fix/crash/leak/null/guid/cursor/scroll/etc. I read the diffs and compared each touched function with
`git show d9efd746:<path>` (RetroPie checkout). Then I checked the Rust port (grep plus porting notes).
"Verified" means I read the d9efd746 code and confirmed the faulty path by reading it. Nothing was run.

Batocera links: `https://github.com/batocera-linux/batocera-emulationstation/commit/<hash>`.

Context: most of Batocera's crash fixes in this area are in code RetroPie never had. Examples:
DetailedContainer, CarouselComponent, subsets, storyboards, bindings, long-press inputs, posted functions.
Several others are already avoided by the port, which is defensive by design (see section "Already avoided").
Few actionable items remain. Items 1 to 3 are the ones I would take.

---

## a. Bug fixes in behavior that is identical at RetroPie d9efd746

### 1. SliderComponent swallows hat (and axis) releases: menus scroll by themselves (rank 1)

* **Batocera**: [1f764d893](https://github.com/batocera-linux/batocera-emulationstation/commit/1f764d8930eb2a30137a1640585ed46827284360)
  "Fix SliderComponent : menu continue scrolling when joystick hat is used" (2019-12-07).
* **Files**: `es-core/src/components/SliderComponent.cpp`.
* **RetroPie d9efd746, what goes wrong**:
  * `SliderComponent.cpp:22-43`: both direction branches end with `return true;` (lines 31 and 40),
    whatever `input.value` is:
    ```cpp
    if(config->isMappedLike("left", input)) {
        if(input.value) setValue(mValue - mSingleIncrement);
        mMoveRate = input.value ? -mSingleIncrement : 0;
        mMoveAccumulator = -MOVE_REPEAT_DELAY;
        return true;
    }
    ```
  * `InputConfig.cpp:91-94`: for hats, `isMappedTo` returns `input.value == 0 || input.value & comp.value`.
    So **any release of hat 0 matches "left" and "right"**, including the release of hat-down.
  * `ComponentList.cpp:55-91`: the row's rightmost element (here the slider) gets the input first. If the
    slider returns true, `listInput(0)` is never called for the up/down release.
  * Result with a d-pad reported as a hat (xpad, most generic USB pads): a tap of down that lands on a slider
    row leaves `mScrollVelocity == 1`.
    1. `LIST_SCROLL_STYLE_SLOW` (`IList.h:42-47`, `{500,500},{0,200}`) moves the cursor again after 500 ms,
       then every 200 ms, until the end of the list.
    2. The runaway stops only on the next up/down press or release.
    3. `PowerSaver::setState(false)` also stays set (`IList.h:212`), so the main loop stops idling
       (`main.cpp:432`). This costs CPU on the DE10-Nano.
  * Affected screens: every slider row in ES menus. Examples: GuiMenu volume (`GuiMenu.cpp:91`, row 0 of
    SOUND SETTINGS) and VRAM (`:410`); screensaver time and sleep time (`GuiGeneralScreensaverOptions.cpp:14,67`);
    video and slideshow screensaver sliders.
  * The slider is the only outlier. OptionListComponent, DateTimeEditComponent and TextEditComponent all
    return false on `value == 0`. ComponentGrid tests `!input.value` after its child.
* **Batocera change**: `return true;` → `return input.value;` in both branches.
* **1:1 risk**: low. Only release events change hands.
  * A release that reaches ComponentList either stops a scroll (the intended ES behavior) or is not mapped
    to up/down/shoulders and falls through as `false`.
  * GuiSettings / MenuComponent only act on `value != 0`.
  * A press still behaves exactly as in ES.
* **Port status**: **bug present**. `src/core/components/slider_component.rs:146-172` returns `true` in both
  branches like ES. No porting note mentions it.
* **Adoption**:
  * In `SliderComponent::input`, return `input.value != 0` from both branches. Keep the `move_rate` /
    `move_accumulator` updates before the return.
  * Add a characterization test: hat-down onto a slider row, then hat release; `ComponentList` velocity
    must be 0.
  * Document as a deliberate deviation in `docs/porting/core-components-base.md`: "ES quirk fixed:
    slider consumed hat releases, menus kept scrolling".
* **Status**: verified (code path read end to end at d9efd746; not run).

### 2. Lists keep scrolling after the view is hidden (launch while scrolling) (rank 2)

* **Batocera**: [cf47387bb](https://github.com/batocera-linux/batocera-emulationstation/commit/cf47387bb4791ec9951a8797b30ae70fc1f841a9)
  "Fix lists can still be in scrolling mode even if they are hidden" (2021-02-18). Adds `IList::onHide()`,
  which calls `stopScrolling()` when scrolling.
* **Files**: `es-core/src/components/IList.h`.
* **RetroPie d9efd746, what goes wrong**:
  * `IList` has no `onHide`, so nothing resets `mScrollVelocity` when the owning view is hidden.
  * Holding down/up, then pressing A on a game:
    1. `ISimpleGameListView::input` (`ISimpleGameListView.cpp:84-91`) calls `launch(cursor)`.
    2. `ViewController::launch` (`ViewController.cpp:265-275`) calls `mCurrentView->onHide()`, then sets
       `mLockInput = true`.
    3. `ViewController::input` (`ViewController.cpp:430-431`, `if(mLockInput) return true;`) **swallows
       the up/down release** if it comes during the 800-1500 ms launch animation.
    4. Otherwise the release happens in-game, while `InputManager` is deinitialized (`FileData.cpp:285`,
       re-init at `:312`), so the event is lost.
    5. The list keeps scrolling during the launch animation (`ViewController::update` keeps updating
       `mCurrentView`, `:452-457`).
    6. After return, `setCursor(game, true)` re-centers the list, but the velocity is still non-zero.
       The gamelist then scrolls by itself until the next up/down press or release.
  * B and quick-select are already covered in RetroPie through `onFocusLost()` → `mList.stopScrolling(true)`
    (`DetailedGameListView.cpp:312-315`, Video/Basic/Grid equivalents). The launch path is not covered.
* **Batocera change**:
  ```cpp
  virtual void onHide() override {
      GuiComponent::onHide();
      if (isScrolling()) stopScrolling();
  }
  ```
  `isScrolling()` is `mScrollVelocity != 0 && mScrollTier > 0`.
* **1:1 risk**: low. It only changes a stuck-velocity state, and `onHide` is otherwise only called by
  `ViewController` view switches / launch and `Window::deinit`.
* **Port status**: not ported yet. `src/core/components/i_list.rs:256` has `stop_scrolling`; no IList
  implementor overrides `on_hide`. The default `on_hide` only propagates to children
  (`src/core/gui_component.rs:432-436`). The views and `ViewController` are wave-4b stubs.
* **Adoption** (`text_list_component.rs`, `image_grid_component.rs`; `component_list.rs` for symmetry):
  * Override `on_hide` in TextListComponent and ImageGridComponent, through a shared helper:
    ```rust
    if self.ilist().scroll_velocity != 0 { self.stop_scrolling(false) }
    ```
  * Use `scroll_velocity != 0`, not Batocera's `isScrolling()`. A hold shorter than the first tier
    (tier 0, < 500 ms) has the same runaway problem.
  * Call it **before** propagating `on_hide` to children.
    * `stopScrolling` fires `onCursorChanged(CURSOR_STOPPED)`, which calls `updateInfoPanel`
      (`mVideo->setVideo`, image loads).
    * Doing it first lets the video component then receive its own `on_hide` and stay stopped.
  * Do not apply it to SystemView. It overrides `onHide` without calling the base (`SystemView.cpp:692-695`),
    and A already calls `stopScrolling()` there (`:180-184`).
  * Document as a deviation in `docs/porting/core-components-lists.md`.
* **Status**: verified (code reading; scenario not reproduced on hardware).

### 3. es_input.cfg written by SDL < 2.26 is not recognized (SDL 2.26 GUID CRC16) (rank 3)

* **Batocera**:
  * [608760a61](https://github.com/batocera-linux/batocera-emulationstation/commit/608760a61985580f5293fc8e307015931cbcc836)
    "SDL2 2.26 changed the Joysticks Guid format. Make configurations retro-compatible" (2022-11-24).
  * [c0acf4c0e](https://github.com/batocera-linux/batocera-emulationstation/commit/c0acf4c0e) (Win32: zero
    the CRC in every live GUID).
* **Files**: `es-core/src/InputManager.cpp` (`tryLoadInputConfig`).
* **RetroPie d9efd746, what goes wrong**:
  * `InputManager.cpp:313-317`:
    ```cpp
    configNode = root.find_child_by_attribute("inputConfig", "deviceGUID", config->getDeviceGUIDString().c_str());
    if(!configNode)
        configNode = root.find_child_by_attribute("inputConfig", "deviceName", config->getDeviceName().c_str());
    ```
  * SDL 2.26 stores a CRC16 of the joystick name in GUID bytes 2-3 (hex chars 4..7). Older SDL left them 0.
    See SDL commit c1e087394020a8cb9d2a04a1eabbcc23a6a5b20d, cited by Batocera.
  * SDL 2.26 also renames many pads through its controller table. The port's own notes say a wired Xbox 360
    pad is `Xbox 360 Controller`, not the kernel `Microsoft X-Box 360 pad`
    (`docs/porting/backend-native.md:187-188`).
  * So an `es_input.cfg` written on an older RetroPie (Buster, SDL 2.0.10), copied to the port, can miss
    on both checks:
    * MiSTer evdev backend: always SDL 2.26.5 form.
    * SDL backend: SDL ≥ 2.26.
  * When both miss, the pad shows up as unconfigured.
* **Batocera change**:
  * Search order: exact GUID+name; then GUID with chars 4..7 forced to `'0'` **and** same name; then
    GUID only; then name only. The last two only when `allowApproximate`.
  * Because Batocera also requires the name, it adds nothing over RetroPie's name fallback. It does not
    cover the renamed-pad case.
* **1:1 risk**: low, if added as a last fallback (only when ES would report "unconfigured").
  A different pad with the same bus/VID/PID/version but another name would share the config. That is
  what SDL ≤ 2.24 did anyway.
* **Port status**: **not handled**. `src/core/input_manager.rs:424-455` (`load_input_config`) mirrors ES
  exactly. `docs/porting/core-input.md` does not mention GUID retro-compatibility.
* **Adoption**:
  * In `load_input_config`, after the name lookup, add a third lookup: compare `deviceGUID` values with
    hex chars 4..7 replaced by `0` on **both** sides. This covers old-cfg/new-SDL and new-cfg/old-SDL.
  * Keep the ES order: GUID, then name, then CRC-less GUID.
  * In `write_device_config`, keep ES behavior. A stale old-format entry may remain; it is harmless because
    the exact GUID entry is found first.
  * Document as a deviation in `docs/porting/core-input.md`, with a test using an ES-written cfg holding an
    SDL 2.0.10 GUID and the old xpad name.
* **Related RetroPie bug, not fixed by Batocera either** (Batocera HEAD still uses `strcmp`):
  * `GuiInputConfig::filterTrigger` hard-codes GUIDs (`GuiInputConfig.cpp:352`
    `"030000006b1400000209000011010000"` BigBen, CRC bytes 0; `:355` `"03004ab1020500000913000010010000"`
    Anbernic).
  * Under SDL ≥ 2.26 the BigBen GUID can never match. The PS3/BigBen digital-trigger filter silently stops
    working, so the trigger is mapped as a button instead of the analog axis.
  * The port copies the strings: `src/core/guis/gui_input_config.rs:683-685`.
  * Proposal: use the same CRC-agnostic GUID comparison there. Same deviation note.
* **Status**: verified for the ES code. SDL's GUID format and renaming come from Batocera's commit and the
  port's backend notes, not tested by me.

### Already avoided by the port (no action; listed so nobody re-imports them)

| Batocera | RetroPie d9efd746 problem (verified) | Port |
|---|---|---|
| [9b496b3d1](https://github.com/batocera-linux/batocera-emulationstation/commit/9b496b3d16dea97f7598d4c5a7d469d9b446486f) InputManager hotplug crash + Window null config | `removeJoystickByJoystickID` derefs `find()` results without checks (`InputManager.cpp:126-139`); a second `JOYDEVICEADDED` for an open pad leaks the old InputConfig, the axis array and an SDL refcount (`:91-118`); `Window::input` derefs a NULL config | `input_manager.rs:153-212` uses map `remove`/`insert` (no UB, no leak). The SDL backend drops the replaced `Joystick` (`backend/sdl.rs:604-641`), so the refcount stays balanced. Events of unknown devices are ignored (`window_input`, `:285-290`). Documented in `core-input.md` "Deliberate differences" |
| [d262fe863](https://github.com/batocera-linux/batocera-emulationstation/commit/d262fe863a964f73b95b8bed1ad70f941b547c20) animation crash | `stopAnimation`/`finishAnimation` `delete mAnimationMap[slot]` **before** clearing the slot (`GuiComponent.cpp:320-321, 351-352`), so a finished-callback touching the same slot sees a dangling pointer | `gui_component.rs:209-233` `take()`s the slot before the controller (and its callback) drops |
| [84f206fde](https://github.com/batocera-linux/batocera-emulationstation/commit/84f206fde9b8e32a4e142fbde64e7f16401df0ec) OptionList empty crash | left/right on an empty list: `mEntries.at(0)` throws | `option_list_component.rs:475-477` ignores the input (documented in the code) |
| [f809c8e27](https://github.com/batocera-linux/batocera-emulationstation/commit/f809c8e27bfddbf4270f7887ecacaf1138710e34) CJK title overlay crash | `substr(0, 2)` cuts a UTF-8 char (`IList.h:278`) | `i_list.rs:458-463` uses `from_utf8_lossy` (U+FFFD), marked as an ES quirk |
| [9dbd4b9bf](https://github.com/batocera-linux/batocera-emulationstation/commit/9dbd4b9bfea5998d07b829ce40cd3895ee2cfc9e) HelpComponent null grid | `HelpComponent::setOpacity` derefs a null `mGrid` (`HelpComponent.cpp:130`); no RetroPie caller | `help_component.rs:206-207` guards it |
| [ab218fba1](https://github.com/batocera-linux/batocera-emulationstation/commit/ab218fba131a1382c808ff6617155291f089749f) ASAN: `Animation` virtual dtor | Already present in RetroPie (`Animation.h:10`) | n/a |
| [a05325132](https://github.com/batocera-linux/batocera-emulationstation/commit/a0532513237d05e37e4e8110acc23f0d7bddb3eb) (incidental) | `mixerCard = Settings::getString("AudioCard").c_str()` keeps a pointer into the settings map (`VolumeControl.cpp:90-91`); after `setString`, `deinit` detaches with the new or a freed buffer | `volume_control.rs:119-120, 242-243` owns `String`s |

### Checked, not applicable to RetroPie d9efd746

* [8f361f778](https://github.com/batocera-linux/batocera-emulationstation/commit/8f361f7785c7a0d343d4509b715401035bc022d5)
  (no theme / no system view crash): RetroPie calls `getDefaultElements()` before the `hasView("system")`
  early return (`SystemView.cpp:411-414`). The crash comes from Batocera's refactor.
* [f675a2239](https://github.com/batocera-linux/batocera-emulationstation/commit/f675a2239c71facb86baba6736db8f21c793174a)
  (subset crash): RetroPie has no subsets.
* [191cf6ef8](https://github.com/batocera-linux/batocera-emulationstation/commit/191cf6ef870b426a90013c34f0170ab1bc66de61)
  CarouselComponent; [ecf0ca7e3](https://github.com/batocera-linux/batocera-emulationstation/commit/ecf0ca7e392bba69878eb0b6264f657f10d9b74a),
  [c5ceca49a](https://github.com/batocera-linux/batocera-emulationstation/commit/c5ceca49a8f0caf2005b639a327b80751464907f),
  [6438bb498](https://github.com/batocera-linux/batocera-emulationstation/commit/6438bb498fafe04b6802b858c00bef1f8c06397d)
  (DetailedContainer and posted functions); [7515d9800](https://github.com/batocera-linux/batocera-emulationstation/commit/7515d9800)
  (long-press favorites): Batocera-only code.
* [b888ff636](https://github.com/batocera-linux/batocera-emulationstation/commit/b888ff636385e5ffa6a451b5fca47992ed762055)
  (screensaver input not resetting the sleep timer): already fixed in RetroPie (`Window.cpp:119-124`).
* [2c59d8382](https://github.com/batocera-linux/batocera-emulationstation/commit/2c59d8382b8143a2965b92887bf470394a858b31)
  (`IList::remove` reorder): RetroPie fires `onCursorChanged` before `erase` (`IList.h:198-207`). The
  callback still sees a valid entry, and the `FileData` is deleted afterwards (`BasicGameListView.cpp:202-207`).
  No crash path in RetroPie; it is Batocera's collection refresh flow.
* [42ab4d4f6](https://github.com/batocera-linux/batocera-emulationstation/commit/42ab4d4f64c59c4508cd0d58905237e74b757b2d)
  (screensaver media picking): RetroPie rewrote picking as a shuffled bag with a miss counter
  (`SystemScreenSaver.cpp:433-470`).
* [91b098cc2](https://github.com/batocera-linux/batocera-emulationstation/commit/91b098cc2e795a141b9bfed7329f8b38966e9956)
  (slider value-changed callback storm): RetroPie's slider has no callback.
* [c1918b68c](https://github.com/batocera-linux/batocera-emulationstation/commit/c1918b68cee0847b7ec0a110950dfd8886664ce5),
  [0ba475c17](https://github.com/batocera-linux/batocera-emulationstation/commit/0ba475c1735195ac479e0864bc1cedf1a8743d26):
  Batocera-only APIs (`setCursorIndex`, OSK `setCursorTo`).
* [8dc3f8153](https://github.com/batocera-linux/batocera-emulationstation/commit/8dc3f81532e896675b75250d01761b8483863ca5)
  (hotkey row non-skippable): Batocera's input list and hotkey semantics differ from RetroPie's.
* [50bce3c1c](https://github.com/batocera-linux/batocera-emulationstation/commit/50bce3c1c8ae6b2f5b592ca37da63d8c5f1b21c7),
  [1a390cfe9](https://github.com/batocera-linux/batocera-emulationstation/commit/1a390cfe9d7b297983949350b33d1b734eaf8564),
  [92375cddb](https://github.com/batocera-linux/batocera-emulationstation/commit/92375cddb): theme semantics or
  extensions (see d).
* No Batocera fix found for RetroPie's include recursion (a self-including theme overflows the stack;
  kept as a quirk in `core-theme.md`). Batocera's `appendFile` has no cycle guard either.
* Audio: Batocera replaced RetroPie's SDL-callback mixer wholesale with SDL_mixer and PulseAudio
  (dfd2ed8cd, 2c6fb49fb, 7824d33b2). No targeted fix maps onto RetroPie's `AudioManager.cpp`. The race
  between `mixAudio` and `registerSound` (no `SDL_LockAudio`) is already solved in the port with per-sound
  mutexes (`docs/porting/core-audio.md`).

---

## b. Performance fixes with no visible behavior change

### 4. Cache theme XML files and existence checks while system themes load (rank 4)

* **Batocera**:
  * [6c6a6d660](https://github.com/batocera-linux/batocera-emulationstation/commit/6c6a6d660da8243e9986772ed6095a8541c36924)
    "[Themes] Optimize loading" (`ThemeFileCache`: parsed `pugi::xml_document` per path, cleared after load).
  * [69ad4218f](https://github.com/batocera-linux/batocera-emulationstation/commit/69ad4218f464996ab226ce1fa9f331fd94a5a7b4)
    "Loading speed improvements using file caching" (FileSystem exists cache).
* **RetroPie d9efd746**:
  * Each system gets its own `ThemeData::loadFile` (`SystemData.cpp:583-600`).
  * `parseIncludes` re-checks `fileExists` and re-reads and re-parses every include
    (`ThemeData.cpp:292-317`, `includeDoc.load_file(path)`).
  * Themes like carbon have one `theme.xml` per system that includes the same large shared XML. With N
    systems, the shared file is read and parsed N times. Every PATH property also stats its file once per
    system.
* **Batocera change**: process-wide document cache keyed by path, cleared after systems are loaded.
* **1:1 risk**: none for valid inputs. The same bytes are parsed, errors are identical, and the cache is
  scoped to the load.
* **Port status**: not done. `src/core/theme_data.rs:707-733` (`load_xml_file`) does `std::fs::read`
  per call; `parse_includes` (`:934-978`) and `load_file` (`:855`) stat each time.
* **Adoption**:
  * roxmltree documents borrow their text, so cache the **file bytes** (`HashMap<String, Rc<str>>`)
    rather than DOMs.
  * Optionally also memoize `fs::exists` / `resource_manager::file_exists` results.
  * Use a thread-local cache in `theme_data`, enabled by `SystemData::loadConfig` / `ViewController::reloadAll`
    and cleared right after, so `MaxVRAM` and RAM budgets are untouched outside load.
  * Saves SD-card I/O (the main cost on the DE10-Nano); parse CPU is unchanged.
  * Record it under "Deliberate differences" in `docs/porting/core-theme.md`: "a theme file edited during
    startup is read once".
* **Status**: verified (code reading).

### 5. No per-frame String allocation for settings read in render/update paths (rank 7, low value)

* **Batocera**: [b6d7d7f28](https://github.com/batocera-linux/batocera-emulationstation/commit/b6d7d7f28c82068da21af92e01677b6e47f33623)
  "Optimize Settings access for settings used while rendering" (caches hot settings).
* **RetroPie d9efd746**:
  * `SystemScreenSaver::renderScreenSaver` copies `getString("ScreenSaverBehavior")` every frame
    (`SystemScreenSaver.cpp:345`).
  * `Window::update` / `render` read `getInt` / `getBool` per frame (`Window.cpp:175, 230, 236, 251`).
* **Port**: `settings::get_string` returns a cloned `String` (`src/core/settings.rs:440, 493`). A
  line-by-line port of the screensaver render would allocate every frame, against the project rule.
* **Adoption** (behavior identical): when porting `SystemScreenSaver` / `UIModeController::listen`, add a
  non-allocating accessor (`settings::with_string(name, |s| ...)` or `settings::string_eq(name, "dim")`)
  and use it in render/update paths. No deviation note needed.
* **Status**: verified.

### Not recommended: component-level off-screen culling

* **Batocera**: [5bc3f06e8](https://github.com/batocera-linux/batocera-emulationstation/commit/5bc3f06e803478ff3de088fd7d6decaa029a2515).
* It adds `Renderer::isVisibleOnScreen(translation, size)` early returns to about 15 `render()` methods.
* It ignores rotation, origin and scale, and culls zero-size `GuiComponent`s with visible children, so the
  visible-behavior risk is real.
* The port's software renderer already skips draw commands whose bounds miss the clip/dirty rect
  (`src/core/renderer/software.rs:62-64`).
* RetroPie's `ViewController::render` already culls off-camera views.

---

## c. Optional features (brief)

* **ALSA mixer fallback**
  ([a05325132](https://github.com/batocera-linux/batocera-emulationstation/commit/a0532513237d05e37e4e8110acc23f0d7bddb3eb)):
  * When `AudioDevice` ("Master"/"PCM") is missing, pick the first active element with playback volume.
  * Helps PCs with USB DACs. Cost: one mixer-element loop at init.
  * It is a deviation (ES logs "Failed to find mixer elements!" and disables the volume), so put it behind
    a setting. N/A on MiSTer.
* **Controller connected/disconnected notification** (9b496b3d1, `"%s connected"` popup through
  GuiInfoPopup).
  * Cheap, but it is a new UI behavior. Note that Batocera needed a "known device" check to avoid
    duplicates on the startup double-add.
* **Theme-change progress bar during `reloadAll`**
  ([f675a2239](https://github.com/batocera-linux/batocera-emulationstation/commit/f675a2239c71facb86baba6736db8f21c793174a)
  ViewController part): low cost. It helps on the DE10-Nano, where `reloadAll` is slow.
* **No text-cursor blink while key-repeating**
  ([39493c6e9](https://github.com/batocera-linux/batocera-emulationstation/commit/39493c6e9)): cosmetic.

## d. Do not take

* **Batocera theme format extensions**. They break or diverge from RetroPie theme semantics:
  * subsets (`subset`, `ifSubset`, `appliesTo`);
  * `<variable name= value=>` (3541bc012);
  * `{game:*}` / `{settings.*}` bindings (1a390cfe9, 515e1a8d5);
  * storyboards;
  * `ifArch` / `tinyScreen` / `lang` / `ifHelpPrompts` filters;
  * customView inheritance (f759d01a5);
  * `<menu>` theming;
  * `defaultTransition`, carousel `transitionSpeed`, scrollbars, `<view name="screen">`, `itemTemplate`.
* **Variable semantics change**
  ([50bce3c1c](https://github.com/batocera-linux/batocera-emulationstation/commit/50bce3c1c8ae6b2f5b592ca37da63d8c5f1b21c7)):
  last definition wins and empty values are accepted. RetroPie's first-wins rule is a documented kept quirk
  (`core-theme.md`).
* **Missing include becomes a warning instead of a ThemeException** (Batocera `parseInclude`). This changes
  RetroPie's "whole system theme reset to empty" outcome.
* **Input semantics**:
  * `isMappedLike` rewrite to `joystick1*`;
  * multistate long-press buttons (bf65743d2);
  * A/B swap and `INVERTEDINPUTCONFIG`;
  * hotkey row non-skippable (8dc3f8153);
  * HIDAPI hint changes.
* **Navigation and timing**:
  * ComponentGrid `moveCursor` axis-search removal (56263b82d, made for the OSK);
  * ScrollableContainer 3 s delay (1aeefe482) and slower scrolling (27bf0fa6f);
  * help prompt order (f659fb981).
* **Audio stack replacement** (SDL_mixer, PulseAudio, theme music playlists) and Batocera texture/VRAM
  management in SystemView (058988c82).
* **Component off-screen culling** (5bc3f06e8): see b.

---

## Ranked summary

| # | Item | Batocera | Verified | Port |
|---|---|---|---|---|
| 1 | Slider swallows hat release → menu runaway scroll and PowerSaver stuck off | 1f764d893 | yes | bug present (`slider_component.rs:146-172`) |
| 2 | Lists keep scrolling when hidden (launch while scrolling; `mLockInput` eats the release) | cf47387bb | yes (reading) | to do in the wave-4b views (`on_hide` on IList users) |
| 3 | SDL 2.26 GUID CRC: old `es_input.cfg` not matched; `filterTrigger` hard-coded GUIDs stale | 608760a61 (+c0acf4c0e) | yes (ES code) | not handled (`input_manager.rs:424-455`, `gui_input_config.rs:683-685`) |
| 4 | Theme XML/exists cache during load | 6c6a6d660, 69ad4218f | yes | not done (`theme_data.rs:707, 934`) |
| 5 | Non-allocating settings reads in render paths | b6d7d7f28 | yes | applies when porting the screensaver |
| - | Hotplug / null config / animation slot / empty OptionList / CJK overlay / help null grid / mixer strings | 9b496b3d1, d262fe863, 84f206fde, f809c8e27, 9dbd4b9bf, a05325132 | yes | already avoided |
