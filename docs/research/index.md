# Research

* [Batocera fork analysis](batocera/) - What MiSTerStation could take from Batocera's EmulationStation fork: bug fixes, performance changes, optional features.
* [Native MiSTer Linux system integration](mister-system.md) - How MiSTer's Linux side handles network, Wi-Fi, Bluetooth, services, storage, updates, MiSTer.ini, audio, video, power and system information, and how MiSTerStation can manage them natively, without scripts, with Batocera-style system menus.
* [Decisions on Batocera features, theme extensions and MiSTer system integration](decisions.md) - The user's decisions on how MiSTerStation adds Batocera's features, its theme format extensions and a native MiSTer system integration, recorded for the implementation waves.
* [Performance baseline (wave 6, phase A)](performance-baseline.md) - The measurement harness of the wave 6 performance pass, how to run it, the per-screen baseline of MiSTerStation against the reference ES, and the ranked hot spots grouped for parallel work.
* [FPGA acceleration on the DE10-Nano](mister-fpga-acceleration.md) - How MiSTerStation could replace the MiSTer menu core with its own core that composes layers at scanout and converts and scales video in the FPGA, what Main_MiSTer, the Template's sys framework and the MiSTer kernel allow, and the order of work.
* [A layered composition in the MiSTer's FPGA](mister-fpga-layered-composition.md) - Whether the menu core can make MiSTerStation's UI run at 30 frames a second at native 1920x1080 by composing views as layers at scanout (pages moved by a camera, sprites, affine sprites), which HPS-FPGA and memory paths it can use, the per-scanline DDR budget of each option, the FPGA resources, the software side, the expected frame rate per theme and screen at each stage, what stays impossible and why, the staged plan and the owner's decisions.
* [A background layer composed by the MiSTer's FPGA](mister-fpga-background-layer.md) - Whether and how MiSTerStation should move a theme's bottom full-screen image into a layer the menu core composes and scales at scanout, starting with Hypermax-Plus-PixN's forever-scaling wallpaper: the element classes of the sweep themes, the DDR bandwidth of each pixel format, the composition math, the RTL and its resources, the renderer's side, the estimated gains, the plan, the risks and the owner's decisions.

# Sinden Lightgun driver

