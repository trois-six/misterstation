//! MiSTer HPS audio output: `/dev/MrAudio`.
//!
//! MiSTer Linux has no ALSA PCM device for the HPS audio path (its only
//! ALSA card is `snd-dummy`, plus USB audio when plugged in). The kernel
//! driver `MiSTer-audio-spi` (`CONFIG_SND_MISTER_AUDIO`,
//! `sound/drivers/MiSTer-audio-spi.c`) exposes a character device instead:
//! every `write()` copies interleaved stereo S16LE frames into a 512 KiB
//! DMA ring buffer (about 2.7 s) and tells the FPGA the new write pointer
//! over SPI. The `alsa` module of the core's `sys` framework
//! (`Template_MiSTer/sys/alsa.sv`) reads the ring at 48 kHz (slightly
//! faster while more than 16 KiB are queued), and `audio_out.sv` adds it to
//! the core's audio before Main's master volume attenuation, so it is
//! heard with any core built with ALSA support (the template default),
//! menu core included.
//!
//! The write never blocks and never reports an overrun, so the device
//! thread paces itself ([`PcmSink::paced`]). On its first data after a core
//! (re)load the FPGA jumps its read pointer to the write pointer, dropping
//! that write: a short silence is written when the device opens.
//!
//! The writer thread keeps fewer than 16 KiB queued ([`MRAUDIO_MAX_QUEUED`]),
//! below the level where `alsa.sv` reads faster than 48 kHz (its
//! `hurryup`), so that the FPGA plays at the rate the thread's clock
//! assumes and a video's sound is heard when the clock says.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use super::threaded::PcmSink;

/// Device node of the MiSTer audio driver.
pub(crate) const MRAUDIO_PATH: &str = "/dev/MrAudio";
/// Rate the FPGA plays the ring buffer at.
pub(crate) const MRAUDIO_RATE: u32 = 48000;
/// Frames kept queued at most: the FPGA plays faster (`hurryup`) once 16
/// KiB (4096 frames) are queued and keeps doing so until less than 1 KiB
/// is left, which would run it ahead of the writer's clock and of the
/// time a video's sound is expected to be heard. 4000 frames is 83 ms.
pub(crate) const MRAUDIO_MAX_QUEUED: usize = 4000;

/// Whether the MiSTer audio driver is present.
pub(crate) fn available() -> bool {
    Path::new(MRAUDIO_PATH).exists()
}

pub(crate) struct MrAudioSink {
    file: File,
}

impl MrAudioSink {
    pub(crate) fn open() -> Result<Self, String> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(MRAUDIO_PATH)
            .map_err(|e| format!("{MRAUDIO_PATH}: {e}"))?;
        let mut sink = Self { file };
        // 10 ms of silence, absorbed by the FPGA's first-data resync.
        let silence = [0i16; (MRAUDIO_RATE as usize / 100) * 2];
        sink.write(&silence)
            .map_err(|e| format!("{MRAUDIO_PATH}: {e}"))?;
        Ok(sink)
    }
}

impl PcmSink for MrAudioSink {
    fn rate(&self) -> u32 {
        MRAUDIO_RATE
    }

    fn write(&mut self, frames: &[i16]) -> io::Result<()> {
        if frames.is_empty() {
            return Ok(());
        }
        // the driver wants S16LE (every MiSTer CPU is little-endian);
        // write_all retries interrupted writes and fails on a 0-byte one
        (&self.file).write_all(bytemuck::cast_slice(frames))
    }

    fn paced(&self) -> bool {
        true
    }

    fn max_queued(&self) -> Option<usize> {
        Some(MRAUDIO_MAX_QUEUED)
    }
}
