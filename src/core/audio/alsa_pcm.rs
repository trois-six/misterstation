//! ALSA PCM playback through the kernel interface (`/dev/snd/pcmC*D*p`
//! and the `SNDRV_PCM_IOCTL_*` ioctls of `<sound/asound.h>`), without
//! libasound: what SDL's ALSA backend does with `hw:` devices.
//!
//! The device is opened directly (no dmix), so it fails with `EBUSY` while
//! another program plays on it; ES releases the device whenever no sound
//! plays (`PowerSaver`), which keeps that window short. Parameters:
//! interleaved access, S16_LE (S32_LE as fallback), 2 channels, the
//! requested rate if the hardware has it (else 48000, 44100, ...; the
//! device thread then resamples), and a buffer of about two callback
//! chunks, as SDL's ALSA backend uses (`period = samples`, 2 periods).

use std::io;
use std::os::fd::OwnedFd;

use super::threaded::PcmSink;
use crate::core::sys::alsa::{self, HwParams, SndInterval, SndMask};

const SNDRV_PCM_HW_PARAM_ACCESS: usize = 0;
const SNDRV_PCM_HW_PARAM_FORMAT: usize = 1;
const SNDRV_PCM_HW_PARAM_SUBFORMAT: usize = 2;
const SNDRV_PCM_HW_PARAM_FIRST_INTERVAL: usize = 8;
const SNDRV_PCM_HW_PARAM_CHANNELS: usize = 10;
const SNDRV_PCM_HW_PARAM_RATE: usize = 11;
const SNDRV_PCM_HW_PARAM_PERIOD_SIZE: usize = 13;
const SNDRV_PCM_HW_PARAM_BUFFER_SIZE: usize = 17;

const SNDRV_PCM_ACCESS_RW_INTERLEAVED: u32 = 3;
const SNDRV_PCM_FORMAT_S16_LE: u32 = 2;
const SNDRV_PCM_FORMAT_S32_LE: u32 = 10;
const SNDRV_PCM_SUBFORMAT_STD: u32 = 0;

impl HwParams {
    /// `_snd_pcm_hw_params_any`: everything allowed.
    fn any() -> Self {
        Self {
            flags: 0,
            masks: [SndMask {
                bits: [u32::MAX; 8],
            }; 3],
            mres: [SndMask { bits: [0; 8] }; 5],
            intervals: [SndInterval {
                min: 0,
                max: u32::MAX,
                flags: 0,
            }; 12],
            ires: [SndInterval {
                min: 0,
                max: 0,
                flags: 0,
            }; 9],
            rmask: u32::MAX,
            cmask: 0,
            info: u32::MAX,
            msbits: 0,
            rate_num: 0,
            rate_den: 0,
            fifo_size: 0,
            reserved: [0; 64],
        }
    }

    fn set_mask(&mut self, param: usize, bit: u32) {
        let m = &mut self.masks[param];
        m.bits = [0; 8];
        m.bits[(bit / 32) as usize] = 1 << (bit % 32);
    }

    fn set_interval(&mut self, param: usize, min: u32, max: u32) {
        let i = &mut self.intervals[param - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL];
        i.min = min;
        i.max = max;
        // integer
        i.flags = 1 << 2;
    }

    fn interval(&self, param: usize) -> (u32, u32) {
        let i = &self.intervals[param - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL];
        (i.min, i.max)
    }

    fn has_bit(&self, param: usize, bit: u32) -> bool {
        self.masks[param].bits[(bit / 32) as usize] & (1 << (bit % 32)) != 0
    }
}

/// The first ALSA playback device: `/dev/snd/pcmC<c>D<d>p` with the
/// smallest card, then device, number (card 0 device 0 is ALSA's default).
pub(crate) fn find_playback_device() -> Option<String> {
    let mut best: Option<(u32, u32, String)> = None;
    for entry in std::fs::read_dir("/dev/snd").ok()?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix("pcmC").and_then(|r| r.strip_suffix('p')) else {
            continue;
        };
        let Some((c, d)) = rest.split_once('D') else {
            continue;
        };
        let (Ok(c), Ok(d)) = (c.parse::<u32>(), d.parse::<u32>()) else {
            continue;
        };
        if best.as_ref().is_none_or(|(bc, bd, _)| (c, d) < (*bc, *bd)) {
            best = Some((c, d, format!("/dev/snd/{name}")));
        }
    }
    best.map(|(_, _, p)| p)
}

pub(crate) struct AlsaSink {
    fd: OwnedFd,
    rate: u32,
    s32: bool,
    /// Conversion buffer for S32 devices.
    buf32: Vec<i32>,
}

fn refine(fd: &OwnedFd, p: &HwParams) -> Option<HwParams> {
    let mut q = *p;
    alsa::pcm_hw_refine(fd, &mut q).ok().map(|()| q)
}

impl AlsaSink {
    /// Opens and configures `path` for interleaved stereo at (preferably)
    /// `rate`, with a buffer of about two `chunk` frames.
    pub(crate) fn open(path: &str, rate: u32, chunk: u32) -> Result<Self, String> {
        let fd = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map(OwnedFd::from)
            .map_err(|e| format!("{path}: {e}"))?;

        let mut base = HwParams::any();
        base.set_mask(SNDRV_PCM_HW_PARAM_ACCESS, SNDRV_PCM_ACCESS_RW_INTERLEAVED);
        base.set_mask(SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
        base.set_interval(SNDRV_PCM_HW_PARAM_CHANNELS, 2, 2);
        let caps =
            refine(&fd, &base).ok_or_else(|| format!("{path}: no interleaved stereo playback"))?;

        let format = [SNDRV_PCM_FORMAT_S16_LE, SNDRV_PCM_FORMAT_S32_LE]
            .into_iter()
            .find(|&f| caps.has_bit(SNDRV_PCM_HW_PARAM_FORMAT, f))
            .ok_or_else(|| format!("{path}: no S16_LE or S32_LE format"))?;
        base.set_mask(SNDRV_PCM_HW_PARAM_FORMAT, format);

        let mut params = None;
        for r in [rate, 48000, 44100, 32000, 96000, 22050, 88200] {
            let mut p = base;
            p.set_interval(SNDRV_PCM_HW_PARAM_RATE, r, r);
            if let Some(p) = refine(&fd, &p) {
                params = Some((p, r));
                break;
            }
        }
        let (rated, dev_rate) = params.ok_or_else(|| format!("{path}: no usable sample rate"))?;

        // About two callback chunks of buffer, SDL-like.
        let chunk_dev = (chunk as u64 * dev_rate as u64 / rate.max(1) as u64).max(256) as u32;
        let mut p = rated;
        p.set_interval(
            SNDRV_PCM_HW_PARAM_PERIOD_SIZE,
            256.min(chunk_dev),
            chunk_dev,
        );
        p.set_interval(SNDRV_PCM_HW_PARAM_BUFFER_SIZE, chunk_dev, chunk_dev * 2);
        let mut p = refine(&fd, &p)
            .or_else(|| {
                let mut p = rated;
                p.set_interval(SNDRV_PCM_HW_PARAM_BUFFER_SIZE, 0, chunk_dev * 4);
                refine(&fd, &p)
            })
            .unwrap_or(rated);
        p.rmask = u32::MAX;
        alsa::pcm_hw_params(&fd, &mut p).map_err(|e| format!("{path}: HW_PARAMS: {e}"))?;
        alsa::pcm_prepare(&fd).map_err(|e| format!("{path}: PREPARE: {e}"))?;

        let (got_rate, _) = p.interval(SNDRV_PCM_HW_PARAM_RATE);
        let s32 = format == SNDRV_PCM_FORMAT_S32_LE;
        let max_frames = chunk_dev as usize * 2 + 16;
        Ok(Self {
            fd,
            rate: if got_rate > 0 { got_rate } else { dev_rate },
            s32,
            buf32: if s32 {
                Vec::with_capacity(max_frames * 2)
            } else {
                Vec::new()
            },
        })
    }

    /// Writes the whole frames of `bytes` (`frame_bytes` each), restarting
    /// the stream after an underrun.
    fn writei(fd: &OwnedFd, bytes: &[u8], frame_bytes: usize) -> io::Result<()> {
        let frames = bytes.len() / frame_bytes;
        let mut done = 0usize;
        while done < frames {
            match alsa::pcm_writei(fd, &bytes[done * frame_bytes..], frame_bytes) {
                Ok(n) => done += n,
                Err(e) => match e.raw_os_error() {
                    Some(libc::EINTR) => {}
                    // underrun (or resume after suspend): restart the stream
                    Some(libc::EPIPE) | Some(libc::ESTRPIPE) => {
                        alsa::pcm_prepare(fd)?;
                    }
                    _ => return Err(e),
                },
            }
        }
        Ok(())
    }
}

impl PcmSink for AlsaSink {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn write(&mut self, frames: &[i16]) -> io::Result<()> {
        let n = frames.len() / 2;
        if self.s32 {
            let mut buf = std::mem::take(&mut self.buf32);
            buf.clear();
            buf.extend(frames.iter().map(|&s| (s as i32) << 16));
            let r = Self::writei(&self.fd, bytemuck::cast_slice(&buf[..n * 2]), 8);
            self.buf32 = buf;
            r
        } else {
            Self::writei(&self.fd, bytemuck::cast_slice(&frames[..n * 2]), 4)
        }
    }

    fn paced(&self) -> bool {
        false
    }

    fn queued(&mut self) -> Option<usize> {
        let delay = alsa::pcm_delay(&self.fd).ok()?;
        Some(usize::try_from(delay).unwrap_or(0))
    }

    fn drain(&mut self) {
        let _ = alsa::pcm_drain(&self.fd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_intervals() {
        let mut p = HwParams::any();
        p.set_mask(SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S32_LE);
        assert!(p.has_bit(SNDRV_PCM_HW_PARAM_FORMAT, 10));
        assert!(!p.has_bit(SNDRV_PCM_HW_PARAM_FORMAT, 2));
        p.set_interval(SNDRV_PCM_HW_PARAM_RATE, 44100, 48000);
        assert_eq!(p.interval(SNDRV_PCM_HW_PARAM_RATE), (44100, 48000));
    }
}
