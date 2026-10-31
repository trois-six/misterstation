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

use super::linux::{self, io as io_none, iow, iowr};
use super::threaded::PcmSink;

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

/// `struct snd_mask`.
#[repr(C)]
#[derive(Clone, Copy)]
struct SndMask {
    bits: [u32; 8],
}

/// `struct snd_interval`; `flags` holds the `openmin:1, openmax:1,
/// integer:1, empty:1` bit-fields.
#[repr(C)]
#[derive(Clone, Copy)]
struct SndInterval {
    min: u32,
    max: u32,
    flags: u32,
}

/// `struct snd_pcm_hw_params`.
#[repr(C)]
#[derive(Clone, Copy)]
struct HwParams {
    flags: u32,
    masks: [SndMask; 3],
    mres: [SndMask; 5],
    intervals: [SndInterval; 12],
    ires: [SndInterval; 9],
    rmask: u32,
    cmask: u32,
    info: u32,
    msbits: u32,
    rate_num: u32,
    rate_den: u32,
    fifo_size: libc::c_ulong,
    reserved: [u8; 64],
}

/// `struct snd_xferi`.
#[repr(C)]
struct XferI {
    result: libc::c_long,
    buf: *mut libc::c_void,
    frames: libc::c_ulong,
}

const SNDRV_PCM_IOCTL_HW_REFINE: u32 = iowr::<HwParams>(b'A', 0x10);
const SNDRV_PCM_IOCTL_HW_PARAMS: u32 = iowr::<HwParams>(b'A', 0x11);
const SNDRV_PCM_IOCTL_PREPARE: u32 = io_none(b'A', 0x40);
const SNDRV_PCM_IOCTL_DRAIN: u32 = io_none(b'A', 0x44);
const SNDRV_PCM_IOCTL_WRITEI_FRAMES: u32 = iow::<XferI>(b'A', 0x50);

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
    linux::ioctl_ptr(fd, SNDRV_PCM_IOCTL_HW_REFINE, &mut q)
        .ok()
        .map(|_| q)
}

impl AlsaSink {
    /// Opens and configures `path` for interleaved stereo at (preferably)
    /// `rate`, with a buffer of about two `chunk` frames.
    pub(crate) fn open(path: &str, rate: u32, chunk: u32) -> Result<Self, String> {
        let fd = linux::open(path, libc::O_RDWR).map_err(|e| format!("{path}: {e}"))?;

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
        linux::ioctl_ptr(&fd, SNDRV_PCM_IOCTL_HW_PARAMS, &mut p)
            .map_err(|e| format!("{path}: HW_PARAMS: {e}"))?;
        linux::ioctl_none(&fd, SNDRV_PCM_IOCTL_PREPARE)
            .map_err(|e| format!("{path}: PREPARE: {e}"))?;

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

    fn writei(&mut self, ptr: *const u8, frame_bytes: usize, frames: usize) -> io::Result<()> {
        let mut done = 0usize;
        while done < frames {
            let mut x = XferI {
                result: 0,
                // SAFETY: offset stays within the caller's buffer.
                buf: unsafe { ptr.add(done * frame_bytes) } as *mut libc::c_void,
                frames: (frames - done) as libc::c_ulong,
            };
            match linux::ioctl_ptr(&self.fd, SNDRV_PCM_IOCTL_WRITEI_FRAMES, &mut x) {
                Ok(_) => done += x.result.max(0) as usize,
                Err(e) => match e.raw_os_error() {
                    Some(libc::EINTR) => {}
                    // underrun (or resume after suspend): restart the stream
                    Some(libc::EPIPE) | Some(libc::ESTRPIPE) => {
                        linux::ioctl_none(&self.fd, SNDRV_PCM_IOCTL_PREPARE)?;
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
            let r = self.writei(buf.as_ptr().cast(), 8, n);
            self.buf32 = buf;
            r
        } else {
            self.writei(frames.as_ptr().cast(), 4, n)
        }
    }

    fn paced(&self) -> bool {
        false
    }

    fn drain(&mut self) {
        let _ = linux::ioctl_none(&self.fd, SNDRV_PCM_IOCTL_DRAIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_struct_layouts() {
        let wide = size_of::<libc::c_ulong>() == 8;
        assert_eq!(size_of::<HwParams>(), if wide { 608 } else { 604 });
        assert_eq!(size_of::<XferI>(), if wide { 24 } else { 12 });
        if wide {
            // values from <sound/asound.h> on x86_64
            assert_eq!(SNDRV_PCM_IOCTL_HW_REFINE, 0xC260_4110);
            assert_eq!(SNDRV_PCM_IOCTL_HW_PARAMS, 0xC260_4111);
            assert_eq!(SNDRV_PCM_IOCTL_WRITEI_FRAMES, 0x4018_4150);
        } else {
            assert_eq!(SNDRV_PCM_IOCTL_HW_PARAMS, 0xC25C_4111);
            assert_eq!(SNDRV_PCM_IOCTL_WRITEI_FRAMES, 0x400C_4150);
        }
        assert_eq!(SNDRV_PCM_IOCTL_PREPARE, 0x4140);
        assert_eq!(SNDRV_PCM_IOCTL_DRAIN, 0x4144);
    }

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
