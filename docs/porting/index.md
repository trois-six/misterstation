# Porting notes

* [Architecture and porting rules](/ARCHITECTURE.md) - The conventions all porting notes refer to.

# Platform backends

* [Native backends: fbdev, evdev, desktop window](backend-native.md) - How the framebuffer, evdev and desktop-window backends replace SDL2 while producing SDL 2.26.5's keycodes, joystick numbering and GUIDs so es_input.cfg files keep working.
* [SDL2 and OpenGL backends](backend-sdl-gl.md) - How the SDL2 platform layer and the OpenGL 2.1 / GLES 2.0 renderer backend map onto EmulationStation's Renderer, Renderer_GL21/GLES20 and SDL usage, with deviations and verification.
