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

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;

use super::linux;
use super::threaded::PcmSink;

/// Device node of the MiSTer audio driver.
pub(crate) const MRAUDIO_PATH: &str = "/dev/MrAudio";
/// Rate the FPGA plays the ring buffer at.
pub(crate) const MRAUDIO_RATE: u32 = 48000;

/// Whether the MiSTer audio driver is present.
pub(crate) fn available() -> bool {
    Path::new(MRAUDIO_PATH).exists()
}

pub(crate) struct MrAudioSink {
    fd: OwnedFd,
}

impl MrAudioSink {
    pub(crate) fn open() -> Result<Self, String> {
        let fd = linux::open(MRAUDIO_PATH, libc::O_WRONLY)
            .map_err(|e| format!("{MRAUDIO_PATH}: {e}"))?;
        let mut sink = Self { fd };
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
        // SAFETY: i16 samples are plain bytes; the driver wants S16LE
        // (every MiSTer CPU is little-endian).
        let bytes =
            unsafe { std::slice::from_raw_parts(frames.as_ptr().cast::<u8>(), frames.len() * 2) };
        let mut off = 0;
        while off < bytes.len() {
            // SAFETY: valid buffer of the given length.
            let n = unsafe {
                libc::write(
                    self.fd.as_raw_fd(),
                    bytes[off..].as_ptr().cast(),
                    bytes.len() - off,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "short write"));
            }
            off += n as usize;
        }
        Ok(())
    }

    fn paced(&self) -> bool {
        true
    }
}
