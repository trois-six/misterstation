---
type: Research Report
title: "Clearing the cores' memory under MiSTerStation"
description: "What the official MiSTer menu core clears in the SDRAM add-on and the DDR3 (ranges, rate, value, when, why), what MiSTerStation's menu core clears and when it actually does under MiSTerStation, what Main_MiSTer clears itself, which cores need clean memory at start and which clear their own, what a clear costs in time and DDR bandwidth, and the recommended fix with its costs and board tests."
tags: [research, mister, fpga, menu-core, sdram, ddr3, memory, cores, de10-nano]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-28T20:00:00Z }
sources:
  - { id: menu-sv, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/blob/fa83dc15b9545b58021f62738f0d69bba71ab187/menu.sv", title: "Menu_MiSTer menu.sv (SDRAM probe, SDRAM and DDR3 clearing, pause while the framebuffer is shown)" }
  - { id: menu-ddram, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/blob/fa83dc15b9545b58021f62738f0d69bba71ab187/rtl/ddram.sv", title: "Menu_MiSTer rtl/ddram.sv (8-bit DDR3 interface: one byte per write, writes only from 0x24000000)" }
  - { id: menu-sdram, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/blob/fa83dc15b9545b58021f62738f0d69bba71ab187/rtl/sdram.sv", title: "Menu_MiSTer rtl/sdram.sv (single-access SDRAM controller, 100 MHz)" }
  - { id: menu-pll, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/blob/fa83dc15b9545b58021f62738f0d69bba71ab187/rtl/pll/pll_0002.v", title: "Menu_MiSTer rtl/pll/pll_0002.v (clk_sys 100 MHz)" }
  - { id: menu-initial, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/commit/c0f72654aa6432d357a543af2d6a91cfd6f5358c", title: "Menu_MiSTer initial commit, 2017-06-14 (the clearing and its comment)" }
  - { id: menu-scaler, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/commit/e606d055df28c9421e8e3676c29633fdb7451dd6", title: "Menu_MiSTer \"Clear the scaler buffer as well.\", 2019-02-04 (DDR3 range from 0x30000000 widened to 0x20000000)" }
  - { id: menu-sys, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/commit/d5bfe923c3bdd198536232fe2a9781a2bc64230a", title: "Menu_MiSTer \"Rewrite to use latest version of open source scaler and standard sys framework.\", 2019-05-24 (DDR3 writes only from 0x24000000)" }
  - { id: menu-pr39, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/commit/d83ffe2838d2d57cb4d2ec69e9f20557d4a68052", title: "Menu_MiSTer \"Show the Linux terminal on the core's analog output (#39)\", 2026-10-05 (the clearing paused while the framebuffer is shown)" }
  - { id: mst-menu-sv, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/menu.sv", title: "MiSTerStation menu core: menu.sv (the official clearing kept, DDR3 side on clk_mem behind the arbiter; private repository, not published yet)" }
  - { id: mst-arb, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/rtl/mst/mst_ddr_arb.sv", title: "MiSTerStation menu core: rtl/mst/mst_ddr_arb.sv (compositor first, the clearing one single-beat command when the compositor presents none)" }
  - { id: mst-design, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/design.md", title: "MiSTerStation menu core: design (clocks, DDR clearing, DDR budget, board test 5)" }
  - { id: mst-abi, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.2 (addresses and regions)" }
  - { id: main-fpga, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/fpga_io.cpp", title: "Main_MiSTer fpga_io.cpp (fpga_load_rbf: no clearing)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/video.cpp", title: "Main_MiSTer video.cpp (video_fb_enable: the menu core's status bits [8:5], FB_ADDR)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/user_io.cpp", title: "Main_MiSTer user_io.cpp (sdram_sz, the menu's probe read back, process_ss, DDR ROM loads, cold reset)" }
  - { id: main-main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/main.cpp", title: "Main_MiSTer main.cpp (Main exits when the FPGA is not configured)" }
  - { id: main-support, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/ac2e102990fd4e3df83809565873db2d25037ecf/support", title: "Main_MiSTer support/ (DDR3 addresses of the n64, x86, neogeo, saturn, minimig, c64 and megadrive helpers)" }
  - { id: uboot, resource: "https://github.com/MiSTer-devel/u-boot_MiSTer/blob/8dcc3484aac6f07314538e82530d446083085e12/include/configs/socfpga_de10_nano.h", title: "u-boot_MiSTer socfpga_de10_nano.h (core=menu.rbf, fpgaload at boot)" }
  - { id: main-499, resource: "https://github.com/MiSTer-devel/Main_MiSTer/issues/499", title: "Main_MiSTer #499: SDRAM module not detected when using bootcore=lastcore and no timeout (\"Menu core must be run for short time for correct work\")" }
  - { id: main-192, resource: "https://github.com/MiSTer-devel/Main_MiSTer/issues/192", title: "Main_MiSTer #192: NeoGeo memory issue when used as bootcore=lastcore" }
  - { id: neogeo-69, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/issues/69", title: "NeoGeo_MiSTer #69: Loading Neo Geo core without loading Menu core first" }
  - { id: neogeo-101, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/issues/101", title: "NeoGeo_MiSTer #101: Error detecting memory size when bootcore is used (\"MiSTer has to boot into Menu core at start\")" }
  - { id: neogeo-235, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/issues/235", title: "NeoGeo_MiSTer #235: Bugs not enough memory in autoboot (also through Zaparoo)" }
  - { id: msx-23, resource: "https://github.com/MiSTer-devel/MSX_MiSTer/issues/23", title: "MSX_MiSTer #23: hang up on reloading core (\"it highly depends on initial content of RAM. Long reset provides the cold boot\")" }
  - { id: zx-48, resource: "https://github.com/MiSTer-devel/ZX-Spectrum_MISTer/issues/48", title: "ZX-Spectrum_MISTer #48: Doesn't really work, unless sometimes from cold boot (after another core)" }
  - { id: c64-47, resource: "https://github.com/MiSTer-devel/C64_MiSTer/issues/47", title: "C64_MiSTer #47: Reset acts like a power cycle and clears memory (\"BIOS of C64 unfortunately uses uninitialized memory\")" }
  - { id: nes-341, resource: "https://github.com/MiSTer-devel/NES_MiSTer/issues/341", title: "NES_MiSTer #341: Ballblazer: odd audio behavior influenced by a previously loaded game" }
  - { id: nes-412, resource: "https://github.com/MiSTer-devel/NES_MiSTer/issues/412", title: "NES_MiSTer #412: Metroid, Ridley's fireball pattern (RAM initialization)" }
  - { id: tg16-109, resource: "https://github.com/MiSTer-devel/TurboGrafx16_MiSTer/issues/109", title: "TurboGrafx16_MiSTer #109: Rock-On, sprites remaining from the previous game (VRAM clear added in the core)" }
  - { id: psx-227, resource: "https://github.com/MiSTer-devel/PSX_MiSTer/issues/227", title: "PSX_MiSTer #227: Demo One graphics garbage (framebuffer data outside the picture)" }
  - { id: psx-232, resource: "https://github.com/MiSTer-devel/PSX_MiSTer/issues/232", title: "PSX_MiSTer #232: Lone Soldier title screen garbage (\"just data in the framebuffer\")" }
  - { id: psx-274, resource: "https://github.com/MiSTer-devel/PSX_MiSTer/issues/274", title: "PSX_MiSTer #274: Question about DDR3 usage (VRAM in DDR3)" }
  - { id: coleco-28, resource: "https://github.com/MiSTer-devel/ColecoVision_MiSTer/issues/28", title: "ColecoVision_MiSTer #28: garbled screen after the BIOS logo, MGL loads (cause unknown)" }
  - { id: snes-sv, resource: "https://github.com/MiSTer-devel/SNES_MiSTer/blob/3ac236af3013a4c96bdaf11b5a917a117f25dff6/SNES.sv", title: "SNES_MiSTer SNES.sv (WRAM and ARAM filled after each cartridge load, \"Initial WRAM\" and \"Initial ARAM\" options)" }
  - { id: nes-sv, resource: "https://github.com/MiSTer-devel/NES_MiSTer/blob/cf7fe6c394b9568896b903c62b38aa4ee58491f2/NES.sv", title: "NES_MiSTer NES.sv (\"RAM Clear\" option: No, $00, $FF, Random)" }
  - { id: c64-sv, resource: "https://github.com/MiSTer-devel/C64_MiSTer/blob/88354ba0b69c7168f2f7439266f88d936ae64de3/c64.sv", title: "C64_MiSTer c64.sv (\"Clear RAM on Reset\" option)" }
  - { id: n64-pif, resource: "https://github.com/MiSTer-devel/N64_MiSTer/blob/5725381706e0710c1eb6d38b46f6675fc05a12ce/rtl/PIF.vhd", title: "N64_MiSTer rtl/PIF.vhd (clears the PIF RAM, not RDRAM)" }
  - { id: ao486-sv, resource: "https://github.com/MiSTer-devel/ao486_MiSTer/blob/5144cb2c2d6d56d793587c978fa643569ec71801/ao486.sv", title: "ao486_MiSTer ao486.sv (PC memory in DDR3 from 0x30000000)" }
  - { id: ngpc, resource: "https://github.com/MiSTer-devel/NGPC_MiSTer/blob/238299fd4c128406d506daa787e5b6abf92915ad/rtl/soc/ngp_wram_clear.sv", title: "NGPC_MiSTer rtl/soc/ngp_wram_clear.sv (work RAM cleared by the core)" }
  - { id: vb, resource: "https://github.com/MiSTer-devel/VirtualBoy_MiSTer/blob/cd5c9392056dbb0c4f33959383f995e782855838/rtl/Mem/vb_cart_ram_clear.sv", title: "VirtualBoy_MiSTer rtl/Mem/vb_cart_ram_clear.sv (cartridge RAM cleared by the core)" }
  - { id: layered, resource: mister-fpga-layered-composition.md, title: "A layered composition in the MiSTer's FPGA (section 4: memory paths and the CPU's price; section 5: the 448 MB above 0x24000000 and the finding)" }
  - { id: bgl, resource: mister-fpga-background-layer.md, title: "A background layer composed by the MiSTer's FPGA (section 9, step 0's board measurements of 2026-11-27, in a branch not yet merged at this writing)" }
  - { id: decisions, resource: decisions.md, title: "Owner's decisions (FPGA layered composition: the 448 MB above 0x24000000 cleared before a game)" }
  - { id: menu-core-rs, resource: ../../src/app/mister/menu_core.rs, title: "MiSTerStation mister::menu_core (loading misterstation-menu.rbf, Main restarting with the framebuffer hidden)" }
  - { id: es-launch, resource: ../../src/app/views/view_controller.rs, title: "MiSTerStation view_controller.rs launch_durations (ES's launch animations: fade 800 ms, slide 1500 ms, fast fade 400 ms, fast slide 750 ms, instant 10 ms)" }
---

# Clearing the cores' memory under MiSTerStation

> Part of the [research notes](index.md). Status: research, nothing
> changed. It follows the finding of the [layered composition
> study](mister-fpga-layered-composition.md)[^layered] (section 5): the
> menu core clears the cores' memory only while Main's framebuffer is
> hidden, and MiSTerStation shows it almost all the time.

## Recommendation, in short

* **The finding is confirmed, and it is not new to MiSTerStation.** Both
  menu cores clear the SDRAM add-on and the DDR3 from `0x24000000` with
  zeros only while Main does not show the Linux framebuffer. Under
  MiSTerStation the DDR3 is in practice **never** cleared, and the
  SDRAM only in its lowest few MB at each menu core load. But the
  official clearing is slow, best-effort housekeeping: a single byte
  every 32 clocks. It takes 21.5 s before the first DDR3 byte and
  172 s for a full round. It only ever covers the first 32 MiB of the
  SDRAM. Stock MiSTer launches cores without it all the time: from
  another core's OSD, through MGL or Zaparoo, through `bootcore`, or
  after less than 21.5 s on the menu[^menu-sv][^menu-ddram].
* **The risk is real but narrow.** No core was found that needs a clean
  DDR3. The known cases are SDRAM computer cores whose boot code reads
  uninitialized RAM: MSX hangs when reloaded, the ZX Spectrum fails after
  another core, and the C64 clears itself for that reason. A few games
  also seed randomness from RAM. Sorgelig's answer to those symptoms is
  a "cold reset", which reloads the menu core. MiSTerStation removes
  that remedy, because its own menu core never gets the hidden time to
  clear[^msx-23][^zx-48][^c64-47].
* **Recommended fix (menu core, small):**
  1. Clear at full speed **once, when `misterstation-menu.rbf` is
     loaded**: the whole DDR3 range `0x24000000` - `0x3FFFFFFF` in about
     0.5 to 1 s, and the SDRAM at its controller's rate.
  2. Never pause the SDRAM clearing: the SDRAM is private to the core,
     so the pause buys nothing.
  3. Report "clear done" in the status block.
  4. Before a `load_core`, MiSTerStation waits for that bit, bounded.

  This restores more than the official semantics: memory clean at every
  launch, not after three minutes on the menu. The UI pays nothing,
  because the clear runs while Main restarts and before the UI is on
  screen.
* **When stage B puts pages above `0x24000000`** (already decided by the
  owner), MiSTerStation asks the core to clear what it used before each
  launch: 64 MB in about 80 ms, hidden behind ES's launch animation.
* **Not recommended:** un-pausing today's trickle under the UI. It costs
  the renderer an estimated 3 to 5 % at all times and still needs
  2 minutes per round.

# 1. What the official menu core clears (question 1)

## The mechanism

| | SDRAM add-on | DDR3 |
|---|---|---|
| What | `addr[24:0]`: the **first 32 MiB** of the module, whatever its size (the probe finds 32, 64 or 128 MB; chip select `addr[26]` and row bit `addr[25]` stay 0)[^menu-sv][^menu-sdram] | `0x24000000` - `0x3FFFFFFF` (448 MiB): `ddram.sv` writes only when `addr[28:26]` is non-zero, at `0x20000000 + addr`[^menu-ddram] |
| Value | `0` | `0` |
| Write | one 16-bit word (`wtbt` = 3), at every byte address: each word written twice | one **byte** (`DDRAM_BE` = `1 << addr[2:0]`), a single-beat write |
| Rate | one write every 32 clocks of `clk_sys` (100 MHz[^menu-pll]): 3.125 M addresses a second | the same counter and pulse: 3.125 MB/s |
| A pass | 32 MiB in **10.7 s**, then again: 16 passes per round of the counter | the 29-bit counter goes through `0` - `0x3FFFFFF` first (nothing written): **21.5 s** before the first DDR3 byte, then 448 MiB in **150 s**; a round is **172 s** |
| Starts | when the SDRAM size probe is done (`cfg[15]`), a few microseconds after configuration | the same |
| Pauses | while `FB` (status bit 5) is set, since 2026-10-05 | the same |
| Ends | never: it loops while the core runs | the same |

* **The counter starts at 0 at each configuration** (`reg [28:0] addr = 0`)
  and holds its place during a pause. So the progress is the core's
  hidden time, summed since its last load.
* **What `FB` means.** Main sets the menu core's status bits `[8:5]` to
  `0xB` only when framebuffer 0 is shown: the Linux console, or a
  `/dev/fb0` program such as MiSTerStation (F9). A wallpaper
  (`menu_bg`) uses another framebuffer number and leaves the bit
  clear[^main-video]. With the stock menu, the clearing runs while the
  user browses the OSD and stops in the terminal.
* **A missed write is not retried.** `ddram.sv` samples its request only
  in a cycle where `DDRAM_BUSY` is low. A pulse that falls on a busy
  cycle is lost, and the counter moves on; the next round (172 s later)
  gets that byte[^menu-ddram].
* **The same core probes the SDRAM size.** It writes test values at
  `0x4000000`, `0x2000000`, `0` and `0x1000000`, reads them back and
  reports the module type in `status_menumask`. Main stores it at
  `0x1FFFFF00`, where it survives core loads until power-off. Cores such
  as NeoGeo read it there[^menu-sv][^main-user-io]. The two values above
  32 MiB (`2064` at `0x2000000`, `3128` at `0x4000000`) are never
  cleared.

## History and purpose

| Date | Change |
|---|---|
| 2017-06-14 | Initial commit: SDRAM `addr[24:0]` and DDR3 from `0x30000000` (256 MB), with the comment kept to this day: *"SDRAM and DDR3 RAM are being cleared while this core is working. some cores behave incorrectly if started with non-clean RAM."*[^menu-initial] |
| 2019-02-04 | "Clear the scaler buffer as well.": the DDR3 range widened to the whole 512 MB from `0x20000000`[^menu-scaler] |
| 2019-05-24 | The sys framework with the open-source scaler: DDR3 writes only from `0x24000000`, which leaves the scaler's buffers and Main's framebuffers alone[^menu-sys] |
| 2026-10-05 | #39 "Show the Linux terminal on the core's analog output": `console_out` reads the framebuffer through the same DDRAM port, so the clearing pauses (`ddr_pause = FB \| fb_own`), SDRAM included because the two share the counter[^menu-pr39] |

So the pause was added in October 2026 to share the port. It does not
come from the clearing's purpose: before that, the official menu cleared
while the terminal was shown too.

The purpose is stated only in that comment. The maintainer's answers in
the issues say the same thing more broadly: the MiSTer must boot into the
menu core and run it "for short time for correct work", and a "cold
reset" (Ctrl+Alt+RAlt with LShift) reloads `menu.rbf` to start a core
from a clean state[^main-499][^neogeo-101][^msx-23][^main-user-io]. These
answers cover two services: the SDRAM size probe (NeoGeo) and the
clearing (MSX).

## How much it actually clears

The clearing is housekeeping for a menu that stays on screen. It does
not run before each launch:

* Launching less than 21.5 s after the menu loaded leaves the DDR3
  untouched. Launching less than 10.7 s after leaves part of the SDRAM's
  32 MiB untouched.
* At power-on, u-boot configures the FPGA with `menu.rbf` before Linux
  boots (`core=menu.rbf`, `fpgaload`). The clearing therefore runs during
  the boot, and the boot's length decides how much is done before
  anything else starts[^uboot][^main-main].
* Stock paths that skip it: loading a core from another core's OSD, MGL
  and Zaparoo launches from a core, `bootcore` (at least 2 s on the menu,
  enough for the probe and not for the clearing), and the warm reboot of
  `fpga_load_rbf` with a configuration[^main-fpga][^neogeo-101][^neogeo-235][^zx-48][^msx-23].

# 2. What our core clears, in practice (question 2)

## The same logic, another clock

`misterstation-menu` keeps the official state machine. The SDRAM probe
and the SDRAM clearing run on `clk_sys` at 100 MHz with the same
counter, so 32 MiB take 10.7 s. The SDRAM clearing pauses while `FB` is
set[^mst-menu-sv].

The DDR3 clearing has its own counter on `clk_mem` (133.33 MHz). Its
`FB` is synchronized there, and it pauses the same way. It shares the
DDRAM port with the compositor through `mst_ddr_arb`: the compositor has
priority, and the clearing gets one single-beat write when the
compositor presents no command[^mst-arb][^mst-design]. Rates:
4.17 MB/s, **16.1 s** before `0x24000000`, 448 MiB in **113 s**, a round
in **129 s**.

## What gets cleared under MiSTerStation

The clearing progresses only while `FB` is clear, and MiSTerStation
shows framebuffer 0 whenever it owns the screen:

| Moment | Core | `FB` hidden for | Cleared |
|---|---|---|---|
| Boot | official `menu.rbf` (u-boot) | Linux boot and MiSTerStation's start, until it presses F9 (seconds; to measure) | SDRAM: the first 32 MiB about once per 10.7 s of it; DDR3: nothing unless that time passes 21.5 s |
| `load_core misterstation-menu.rbf` | ours, counter at 0 | from configuration until MiSTerStation takes the screen again: Main restarts with the framebuffer hidden[^menu-core-rs] (about a second; to measure) | SDRAM: the lowest 3 MB or so; DDR3: nothing |
| The UI, browsing | ours | never, except while Main's OSD is open over MiSTerStation (F12 hides the framebuffer) | the counter resumes during OSD time only |
| `load_core` of a game | | | nothing more |
| Return from a game | official `menu.rbf` (Main's exit), then ours | about a second each (to measure) | the lowest few MB of SDRAM, twice; DDR3 nothing |
| MiSTerStation stopped (`misterstation.sh --stop`) | the one running | until it starts again | the stock behavior |
| Fallback: our core missing or failed | official, `FB` shown | never | nothing |

**The official semantics do not survive.** That holds after the load of
our core, after a `load_core menu.rbf` from MiSTerStation (the HTTP API,
the fallback: MiSTerStation shows the framebuffer on the official core
as well), and after a return from a game. The mechanism is identical
and the counter restarts at 0 each time. But "clean memory once the menu
has been shown long enough" never happens, because the framebuffer is
the menu. A game launched from MiSTerStation starts with:

* the DDR3 above `0x24000000` as the previous cores left it, or as
  power-on left it when no core used it;
* the SDRAM as the previous core left it, except its lowest few MB.

# 3. What Main_MiSTer does (question 3)

Main clears nothing before loading a core. `fpga_load_rbf`:

1. hides the OSD and holds the core in reset;
2. reads the file and disables the bridges (`do_bridge(0)`);
3. programs the FPGA;
4. re-enables the bridges and restarts itself (`app_restart`).

It does not touch the DDR3 or the SDRAM[^main-fpga]. With a
configuration (`cfg`), it sets u-boot's environment and reboots warm,
which does not clear the DDR3 either.

What Main does clear or write:

| What | Where | When |
|---|---|---|
| Save-state slots | `ss_base` (from the core's `SS<base>:<size>` configuration string, between `0x20000000` and `0x40000000`; GBA's legacy `0x3E000000`), four slots | **zeroed** (`memset`) at each game load, then filled from the `.ss` files and their counter set to `0xFFFFFFFF` (`process_ss`). So stale save states can never be saved over a user's file[^main-user-io] |
| ROMs and data loaded to DDR3 | the core's `load_addr` (MGL or OSD `F` lines into `0x20000000` - `0x3FFFFFFF`) | written in place, no padding: bytes past the file keep what was there[^main-user-io] |
| SDRAM size | `0x1FFFFF00` (in Linux's 512 MB) | read from the menu core's probe the first time Main runs on it; read by cores later[^main-user-io] |
| Helpers' shared memory | N64 RDRAM `0x30000000` (cheats) and fast ROM load `0x32000000`, x86 `0x30000000` and `0x300CE000`, NeoGeo `0x30000000` and `0x38000000`, Saturn CD `0x31000000`, Minimig `0x27800000` and `0x27FF4000`, C64 and Mega Drive+ `0x30000000`, Mac Ethernet `0x30400000` | per core, its own data only[^main-support] |

It also has these menu-core-specific paths: `is_menu()` drives the `FB`
status bits, and the probe is read back. The cold reset key combination
(with LShift) loads `menu.rbf`; held for a second, it reboots. Main has
no "ram clear" or "clean" option in `MiSTer.ini` (`cfg.cpp`). **Main
relies on the menu core** for clean memory and for the SDRAM
size[^main-user-io].

# 4. Which cores need clean memory at start (question 4)

## Known cases

Searched in the MiSTer-devel issues for garbage at start, games that only
boot after the menu, reloads, cold boots, `bootcore`, MGL and Zaparoo,
and in the top-level RTL of the large cores:

| Core | Memory | Symptom | Class | Source |
|---|---|---|---|---|
| MSX | SDRAM | reloading the core from within the core freezes on a black screen; "it highly depends on initial content of RAM"; a cold reset (menu core) fixes it | **relies on the menu** | [^msx-23] |
| ZX Spectrum | SDRAM | after another core (Atari 800), a tape `LOAD ""` just resets; works "sometimes from cold boot" | **relies on the menu** (likely, not confirmed by a maintainer) | [^zx-48] |
| NeoGeo | SDRAM | "Not enough memory" errors and Z80 errors when started without the menu core (`bootcore`, Zaparoo) | **needs the menu's SDRAM probe**, not the clearing; MiSTerStation boots through the official menu and its own core probes too, so it is covered | [^neogeo-69][^neogeo-101][^neogeo-235][^main-192][^main-499] |
| C64 | SDRAM | the KERNAL "uses uninitialized memory", so a restart after some programs fails without a clear | **clears itself**: "Clear RAM on Reset" option, on by default | [^c64-47][^c64-sv] |
| SNES | SDRAM and BRAM | (test ROMs and games that read WRAM before writing it) | **clears itself**: after each cartridge load, WRAM and ARAM filled with the chosen pattern ("Initial WRAM", "Initial ARAM") | [^snes-sv] |
| NES | BRAM and SDRAM | Ballblazer's music generated from RAM contents differs after another game; Metroid's RNG | **random by design**: "RAM Clear" option, off by default, to mimic undefined power-on RAM | [^nes-341][^nes-412][^nes-sv] |
| TurboGrafx-16 | BRAM (VRAM) | Rock-On shows sprites left by the previous game | **clears itself** since the fix (VRAM clear) | [^tg16-109] |
| PSX | DDR3 (VRAM), SDRAM (RAM) | some games show "data in the framebuffer" outside the picture (cropping hides it) | **shows what is there**: cosmetic, as on real hardware | [^psx-227][^psx-232][^psx-274] |
| ColecoVision | SDRAM (cartridge) | garbled screen after the BIOS on MGL loads (20260603 core) | **unknown**: possibly memory, possibly `direct_video`; a board test can tell | [^coleco-28] |

Not found: no issue blames DDR3 content left by another core in the
DDR3-heavy cores:

* N64: RDRAM at `0x30000000`, cleared neither by the core (`PIF.vhd`
  clears the PIF RAM only) nor by the console's boot;
* ao486: PC memory at `0x30000000` - `0x3FFFFFFF`, tested by the BIOS
  POST;
* PSX: VRAM in DDR3;
* Saturn;
* Minimig: Kickstart validates `ExecBase` by checksum.

Those cores either do not read memory before writing it, or would
already misbehave on stock MiSTer, where quick launches (under 21.5 s)
never get a clean DDR3[^n64-pif][^ao486-sv][^main-support]. This is a
search, not a proof: about 300 cores were not all read.

## Who clears what

* **Cores that clear their own memory**: SNES, C64 (option, default on),
  TurboGrafx-16 (VRAM), NGPC (`ngp_wram_clear.sv`), Virtual Boy (cart
  RAM, `vb_cart_ram_clear.sv`)[^snes-sv][^c64-sv][^tg16-109][^ngpc][^vb].
  Main also zeroes every core's save-state slots.
* **Cores that leave memory undefined on purpose**: NES (option, default
  off), and every core that emulates power-on RAM.
* **Cores that rely on the menu**: MSX and probably the ZX Spectrum.
  Probably other computer cores whose boot code reads RAM before writing
  it: the SDRAM add-on holds their main memory. All of them rely on the
  SDRAM, not the DDR3.
* **Cores that need the menu's SDRAM probe**: NeoGeo (and any core
  reading `sdram_sz`). MiSTerStation keeps that service.

## The risk in plain terms

Under MiSTerStation, a computer core launched after another core can
fail the way MSX #23 and ZX Spectrum #48 describe: a black screen, a
freeze or a reset loop. The usual remedy, a cold reset, does not help,
because the next menu core never gets the hidden time to clear. A few
games will also play with a different random seed, as they do after a
core switch on stock MiSTer.

Some cores show uninitialized memory as pixels: the PSX's framebuffer
margins, and the first frames of some N64 and arcade games. Once
MiSTerStation keeps pages above `0x24000000` (stage B), those pixels
could show fragments of MiSTerStation's UI instead of noise.

# 5. Time and bandwidth (question 5)

## How long a clear takes

| Clear | Rate | 32 MiB SDRAM | 128 MiB SDRAM | 448 MiB DDR3 |
|---|---|---|---|---|
| Official trickle (one write every 32 clocks, 100 MHz) | 3.1 MB/s | 10.7 s | (32 MiB only) | 150 s after a 21.5 s gap |
| Ours today (DDR3 at 133.33 MHz) | 4.2 MB/s | 10.7 s | (32 MiB only) | 113 s after a 16.1 s gap |
| SDRAM, today's controller at full rate (9 clocks a 16-bit write: activate, write with auto-precharge, idle) | 22 MB/s | 1.5 s | 6.0 s | |
| SDRAM, a burst write path (full-page bursts, about 90 % of 200 MB/s) | about 180 MB/s | 0.19 s | 0.75 s | |
| DDR3, 4-beat (32-byte) or longer write bursts at the port's peak (64-bit, 133.33 MHz) | up to 1.07 GB/s | | | **0.44 s**; 0.5 to 1 s with the CPU running (to measure) |
| DDR3, single-beat 8-byte writes throttled to one every 4 clocks | 267 MB/s | | | 1.8 s |

The port's write bursts matter. The DDR3 is 32-bit at 400 MHz with
8-beat bursts: 32 bytes per 10 ns slot, about 100 M slots a second. A
single-beat write, whatever its byte enables, takes a whole slot.
Single-beat 8-byte writes at full speed would take every slot of the
DDR3 for 800 MB/s and starve the CPU and the scaler. Bursts of 32 bytes
or more take one slot in three at the port's peak. The arbiter forbids
multi-beat writes today, and holding the grant for a write burst is a
small change[^mst-arb][^layered]. That the HPS controller does not merge
consecutive single writes is an assumption to measure.

## What a clear costs the UI

Step 0 measured the renderer about **3.7 % slower per 100 MB/s** of FPGA
reads (two copies of the Hypermax bench, both CPU cores)[^layered][^bgl].
Writes cost slots as reads do. So:

* **Today's trickle, un-paused under the UI**: 4.2 M single-byte writes
  a second take 4.2 % of the DDR3's slots, like 133 MB/s of bursts. That
  is an estimated 3 to 5 % slower renderer at all times, for a round of
  2 minutes that can never finish before a quick launch. Not worth it.
* **A full-speed clear while the UI runs**: about 1 GB/s means a
  renderer about 35 % slower while it lasts (0.5 to 1 s).
* **The SDRAM add-on** is private to the menu core. MiSTerStation does
  not use it, nor does the CPU. Clearing it at any rate, at any time,
  costs the UI nothing.

## When it could run

| When | Fits | Cost |
|---|---|---|
| **At our core's configuration**, before MiSTerStation takes the screen (Main restarting: about a second) | the whole DDR3 range at full speed (0.5 to 1 s) and the SDRAM (a burst path, or 1.5 to 6 s with today's controller, which costs nothing because it is private) | none on the UI; Main's restart and MiSTerStation's re-acquisition may run up to about 35 % slower during that second |
| **Before `load_core`, behind the launch animation** (ES: fade 800 ms, slide 1500 ms, fast fade 400, fast slide 750, instant 10)[^es-launch] | what MiSTerStation used (64 MB: about 80 ms), or all 448 MB (0.5 to 1 s) | hidden by every transition except "instant", which waits up to the clear's length |
| **While the UI is still** | a slow trickle, or a full-speed burst between frames | breaks "free when idle", fights the compositor's reads and the still screens' animations |
| **Interleaved with the compositor's reads** | today's arbiter, any rate | a constant renderer slowdown (above) |

## Air gap and clock

The clear is local: no network, no download, nothing to install. It must
not depend on the clock either. The core reports completion in a status
bit, and MiSTerStation waits on a monotonic timer, bounded. A clear that
never reports done (an old core, a failed load) delays a launch by at
most the bound, then launches as today and logs it.

# 6. Recommendation and its costs (question 6)

## R1. SDRAM: clear from the core's load, never paused

**Change (core):**

* Give the SDRAM clearing its own counter, separate from the DDR3's.
* Drop the `FB` pause.
* Write at the controller's full rate: a request every 9 clocks instead
  of 32, or a burst path later.
* Report the first completed pass.
* Keep looping afterwards, as the official menu does.

**Range:** the official core clears 32 MiB (`addr[24:0]`), whatever the
probe finds. Clearing the probed size (64 or 128 MB) is closer to the
comment's intent, and costs 3 to 6 s with today's controller. That time
is hidden, since the SDRAM is private. **Owner's decision** (32 MiB as
upstream, or the probed size).

**Cost:** a few registers and a comparator; no UI cost; no software
change.

## R2. DDR3: one full-speed clear at the core's load

**Change (core):**

* A clear engine for `0x24000000` - `0x3FFFFFFF`, full byte enables, in
  write bursts of at least 4 beats (the arbiter keeps the grant through
  a write burst), with the compositor still first.
* It starts when the core is configured and stops at the end. The
  trickle is dropped, or kept for the bytes it missed.
* It reports done in the status block (ABI 1.3, a state bit).

Nothing in MiSTerStation writes there today, so after the clear the
range stays clean until the next launch.

**Change (MiSTerStation):** before `load_core` of a game from our core,
read the state bit. If the clear is not done, wait for it, bounded
(2 s), during the launch animation. When the official menu runs (the
fallback), launch as today.

**Cost:** the engine is about 200 ALMs plus the arbiter's burst grant,
with no timing risk at 133 MHz. On the software side, one status read
per launch and no new thread. On the board, the DDR3 is busy for about a
second while Main restarts.

## R3. Stage B: clear what MiSTerStation used, before each launch

Already decided by the owner for the 448 MB region[^decisions].

**Change:**

* MiSTerStation keeps a bitmap of the 1 MiB blocks it wrote above
  `0x24000000` since the last clear.
* At launch, after its last frame, it writes a clear request with that
  map (or "all") into the table, seq-locked like the rest.
* The core clears those blocks at full speed and sets done.
* MiSTerStation then calls `load_core`.

The launch screen itself must live below `0x24000000` (the UI pages), so
the screen stays up during the clear.

**Cost:** about 80 ms for 64 MB, hidden by the launch animation; R2's
engine with a block list.

The same pattern applies to the SDRAM if stage E uses it.

## Not recommended

* **Un-pausing today's trickle** in our core (the official menu's
  behavior before October 2026). It costs an estimated 3 to 5 % of the
  renderer permanently and finishes a round in 129 s. Stage B's pages
  would also be erased under the UI's feet.
* **Clearing from Linux** through `/dev/mem`: 98 MB/s uncached gives
  4.6 s for 448 MB. The SDRAM add-on cannot be reached from Linux at
  all.
* **Hiding the framebuffer for a while before a launch**: the official
  trickle needs 21.5 s before its first DDR3 byte.
* **Delegating to the game cores**: they are third-party, and only some
  clear their own memory (section 4). The core that can do it is the
  menu core, at its load.

## MiSTerStation's own data in core memory

* **Above `0x24000000`**: nothing today. With stage B, R3 clears it
  before every launch. MiSTerStation must not leave pages there across a
  `load_core`: some cores show uninitialized memory as pixels, so UI
  fragments would appear in a game.
* **`0x21800000` - `0x23FFFFFF`** (the descriptor, `BUF0`, Main's
  framebuffers, the video ring, the tools' region)[^mst-abi]: the
  official menu never clears below `0x24000000`, and Main's own
  framebuffer content sits there on stock MiSTer. Cores cannot expect
  that range to be clean. No obligation. Clearing MiSTerStation's two
  free regions at launch would take about 20 ms, if the owner wants it.
* **The SDRAM add-on**: nothing today; stage E would follow R3.

## Costs and decisions

| Item | Effort | UI cost | Owner's decision |
|---|---|---|---|
| R1 SDRAM never paused, own counter, full rate | small (core) | none | 32 MiB as upstream, or the probed size |
| R2 DDR3 full-speed clear at load, done bit, bounded wait before `load_core` | small to medium (core: burst grant, engine; MiSTerStation: one read and a wait) | none while the UI runs; about a second of DDR3 load while Main restarts | the wait's bound (2 s proposed); drop or keep the trickle |
| R3 clear of the blocks used, before each launch | medium (with stage B) | about 80 ms per 64 MB, behind the launch animation | already decided (stage B) |
| Fallback on the official menu | none | none | accept no clearing there, as stock quick launches |

# 7. What needs a board test

1. **Today's behavior** (confirms the finding).
   * With MiSTerStation on our core, write markers:
     `devmem 0x24000000 32 0x12345678`, the same at `0x30000000` and
     `0x3FFFFFF8`.
   * Browse 5 minutes, launch a game that uses no DDR3, return, read
     the markers.
   * Expected: all survive.
   * Then `misterstation.sh --stop` for 3 minutes. Expected: all read 0
     (the core's design test 5)[^mst-design].
2. **The hidden windows.** From the core's status block frame counter
   and Main's log, measure the time the framebuffer stays hidden at
   boot, after `load_core misterstation-menu.rbf`, and on a return from
   a game. Section 2's "about a second" values come from this.
3. **R2.**
   * Markers as in 1, then MiSTerStation's own load of the core.
   * Expected: all markers read 0 within a second, and the done bit
     set.
   * Record the clear's length in cycles (a status counter), with
     MiSTerStation idle and with it rendering. That gives the DDR3 write
     rate with bursts, the "0.5 to 1 s" above.
4. **The renderer during a clear.** A test command repeats the clear
   (`mstctl`) while the two-copy Hypermax bench runs, as in step 0.
   Record the slowdown and the underruns, which must stay 0.
5. **The SDRAM.** A debug build reads back a sample of addresses after
   its first pass and reports the non-zero count in the status block.
   The HPS cannot reach the SDRAM, so this is the only direct check.
6. **Symptoms, before and after R1 and R2**, launched from MiSTerStation:
   * MSX reloaded after itself (MSX #23);
   * ZX Spectrum after Atari 800 with a tape `LOAD ""` (#48);
   * ColecoVision Beamrider after another SDRAM core (#28).

   Expected: failures before, if the theory holds; none after.
7. **The probe is kept.** Main's log shows "Got SDRAM module type" on our
   core. A large NeoGeo set launched right after boot from MiSTerStation
   shows no "not enough memory".
8. **Launch latency.** Measure from the button to the core's start,
   with each transition style, with and without the bounded wait.
   Expected: no added delay once the done bit is set; "instant" waits at
   most the clear's remaining time.

Note for the layered study: its section 5 calls the official clearing
"one 8-byte write every 32 clocks". It is one **byte** per 32 clocks
(`DDRAM_BE` has a single bit set). The "about two minutes a round" figure
and its conclusion are right[^layered][^menu-ddram].

[^menu-sv]: Menu_MiSTer menu.sv
[^menu-ddram]: Menu_MiSTer rtl/ddram.sv
[^menu-sdram]: Menu_MiSTer rtl/sdram.sv
[^menu-pll]: Menu_MiSTer rtl/pll/pll_0002.v
[^menu-initial]: Menu_MiSTer initial commit
[^menu-scaler]: Menu_MiSTer "Clear the scaler buffer as well."
[^menu-sys]: Menu_MiSTer sys framework rewrite
[^menu-pr39]: Menu_MiSTer #39, the Linux terminal on the analog output
[^mst-menu-sv]: MiSTerStation menu core: menu.sv
[^mst-arb]: MiSTerStation menu core: mst_ddr_arb.sv
[^mst-design]: MiSTerStation menu core: design
[^mst-abi]: MiSTerStation menu core: compositor descriptor ABI 1.2
[^main-fpga]: Main_MiSTer fpga_io.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-user-io]: Main_MiSTer user_io.cpp
[^main-main]: Main_MiSTer main.cpp
[^main-support]: Main_MiSTer support/
[^uboot]: u-boot_MiSTer socfpga_de10_nano.h
[^main-499]: Main_MiSTer #499
[^main-192]: Main_MiSTer #192
[^neogeo-69]: NeoGeo_MiSTer #69
[^neogeo-101]: NeoGeo_MiSTer #101
[^neogeo-235]: NeoGeo_MiSTer #235
[^msx-23]: MSX_MiSTer #23
[^zx-48]: ZX-Spectrum_MISTer #48
[^c64-47]: C64_MiSTer #47
[^nes-341]: NES_MiSTer #341
[^nes-412]: NES_MiSTer #412
[^tg16-109]: TurboGrafx16_MiSTer #109
[^psx-227]: PSX_MiSTer #227
[^psx-232]: PSX_MiSTer #232
[^psx-274]: PSX_MiSTer #274
[^coleco-28]: ColecoVision_MiSTer #28
[^snes-sv]: SNES_MiSTer SNES.sv
[^nes-sv]: NES_MiSTer NES.sv
[^c64-sv]: C64_MiSTer c64.sv
[^n64-pif]: N64_MiSTer rtl/PIF.vhd
[^ao486-sv]: ao486_MiSTer ao486.sv
[^ngpc]: NGPC_MiSTer rtl/soc/ngp_wram_clear.sv
[^vb]: VirtualBoy_MiSTer rtl/Mem/vb_cart_ram_clear.sv
[^layered]: A layered composition in the MiSTer's FPGA
[^bgl]: A background layer composed by the MiSTer's FPGA
[^decisions]: Owner's decisions
[^menu-core-rs]: MiSTerStation mister::menu_core
[^es-launch]: MiSTerStation view_controller.rs launch_durations
