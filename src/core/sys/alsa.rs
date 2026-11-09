//! ALSA's kernel interface (`sound/asound.h`): the control and PCM
//! requests the ALSA backends make, without libasound.

use std::io;
use std::os::fd::AsFd;

use super::ioctl::{self, iowr};

const SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS: u32 = iowr(b'U', 0x16, size_of::<libc::c_int>());

/// `SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS`: (un)subscribes the control
/// descriptor to the element events.
pub fn ctl_subscribe_events(fd: impl AsFd, on: bool) -> io::Result<()> {
    let mut on = libc::c_int::from(on);
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, &mut on).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_numbers_match_linux_headers() {
        assert_eq!(SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, 0xC004_5516);
        let file = tempfile::tempfile().unwrap();
        assert!(ctl_subscribe_events(&file, true).is_err());
    }
}
