//! The framebuffer device's requests (`linux/fb.h`).

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, iow};

const FBIOGET_VSCREENINFO: u32 = 0x4600;
const FBIOGET_FSCREENINFO: u32 = 0x4602;
/// `FBIO_WAITFORVSYNC`: `_IOW('F', 0x20, __u32)`.
const FBIO_WAITFORVSYNC: u32 = iow(b'F', 0x20, size_of::<u32>());

/// `struct fb_bitfield`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, Pod, Zeroable)]
pub struct FbBitfield {
    pub offset: u32,
    pub length: u32,
    pub msb_right: u32,
}

/// `struct fb_var_screeninfo`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, Pod, Zeroable)]
pub struct FbVarScreeninfo {
    pub xres: u32,
    pub yres: u32,
    pub xres_virtual: u32,
    pub yres_virtual: u32,
    pub xoffset: u32,
    pub yoffset: u32,
    pub bits_per_pixel: u32,
    pub grayscale: u32,
    pub red: FbBitfield,
    pub green: FbBitfield,
    pub blue: FbBitfield,
    pub transp: FbBitfield,
    pub nonstd: u32,
    pub activate: u32,
    pub height: u32,
    pub width: u32,
    pub accel_flags: u32,
    pub pixclock: u32,
    pub left_margin: u32,
    pub right_margin: u32,
    pub upper_margin: u32,
    pub lower_margin: u32,
    pub hsync_len: u32,
    pub vsync_len: u32,
    pub sync: u32,
    pub vmode: u32,
    pub rotate: u32,
    pub colorspace: u32,
    pub reserved: [u32; 4],
}

/// `struct fb_fix_screeninfo`, its padding spelled out (the `unsigned
/// long` addresses are 4 bytes on ARMv7, 8 on x86_64 and AArch64).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, Pod, Zeroable)]
pub struct FbFixScreeninfo {
    pub id: [u8; 16],
    pub smem_start: libc::c_ulong,
    pub smem_len: u32,
    pub kind: u32,
    pub type_aux: u32,
    pub visual: u32,
    pub xpanstep: u16,
    pub ypanstep: u16,
    pub ywrapstep: u16,
    pub _pad0: u16,
    pub line_length: u32,
    pub _pad1: [u8; MMIO_PAD],
    pub mmio_start: libc::c_ulong,
    pub mmio_len: u32,
    pub accel: u32,
    pub capabilities: u16,
    pub reserved: [u16; 2],
    pub _pad2: u16,
}

/// The padding before `mmio_start`, to its alignment.
const MMIO_PAD: usize = if size_of::<libc::c_ulong>() == 8 {
    4
} else {
    0
};

// The kernel ABI sizes, checked for each target at compile time.
const _: () = assert!(size_of::<FbVarScreeninfo>() == 160);
const _: () = assert!(
    size_of::<FbFixScreeninfo>()
        == if size_of::<libc::c_ulong>() == 8 {
            80
        } else {
            68
        }
);

/// `FBIOGET_VSCREENINFO`: the mode (resolution, pixel format, offsets).
pub fn get_var_screeninfo(fd: impl AsFd) -> io::Result<FbVarScreeninfo> {
    let mut var = FbVarScreeninfo::default();
    ioctl::legacy(
        fd,
        FBIOGET_VSCREENINFO,
        size_of::<FbVarScreeninfo>(),
        &mut var,
    )?;
    Ok(var)
}

/// `FBIOGET_FSCREENINFO`: the fixed parameters (memory size, line length).
pub fn get_fix_screeninfo(fd: impl AsFd) -> io::Result<FbFixScreeninfo> {
    let mut fix = FbFixScreeninfo::default();
    ioctl::legacy(
        fd,
        FBIOGET_FSCREENINFO,
        size_of::<FbFixScreeninfo>(),
        &mut fix,
    )?;
    Ok(fix)
}

/// `FBIO_WAITFORVSYNC` on CRTC `crtc`: waits for the next vertical blank.
pub fn wait_for_vsync(fd: impl AsFd, crtc: u32) -> io::Result<()> {
    ioctl::write(fd, FBIO_WAITFORVSYNC, &crtc).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_and_requests() {
        assert_eq!(FBIO_WAITFORVSYNC, 0x4004_4620);
        let wide = size_of::<libc::c_ulong>() == 8;
        assert_eq!(
            std::mem::offset_of!(FbFixScreeninfo, line_length),
            if wide { 48 } else { 44 }
        );
        assert_eq!(
            std::mem::offset_of!(FbFixScreeninfo, mmio_start),
            if wide { 56 } else { 48 }
        );
        assert_eq!(
            std::mem::offset_of!(FbFixScreeninfo, capabilities),
            if wide { 72 } else { 60 }
        );
        let file = tempfile::tempfile().unwrap();
        assert!(get_var_screeninfo(&file).is_err());
        assert!(get_fix_screeninfo(&file).is_err());
        assert!(wait_for_vsync(&file, 0).is_err());
    }
}
