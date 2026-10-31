//! Audio platform layer (not an ES file): what ES gets from SDL2's audio
//! subsystem. Ported from SDL 2.26 where ES depends on its exact output
//! (`SDL_LoadWAV`, `SDL_BuildAudioCVT` / `SDL_ConvertAudio`,
//! `SDL_MixAudioFormat`), plus the output devices.

#[allow(dead_code)]
mod resampler_filter;
