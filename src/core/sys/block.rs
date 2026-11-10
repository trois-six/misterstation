//! Block and loop devices (`linux/fs.h`, `linux/loop.h`).

use std::io;
use std::os::fd::AsFd;

use super::ioctl;

/// `BLKFLSBUF`: `_IO(0x12, 97)`.
const BLKFLSBUF: u32 = ioctl::io(0x12, 97);
/// `BLKRRPART`: `_IO(0x12, 95)`.
const BLKRRPART: u32 = ioctl::io(0x12, 95);
/// `LOOP_CLR_FD`.
const LOOP_CLR_FD: u32 = 0x4C01;
/// `LOOP_CTL_GET_FREE`.
const LOOP_CTL_GET_FREE: u32 = 0x4C82;

/// `BLKFLSBUF`: drops the device's buffer cache, so the next read comes
/// from the device (refused on a regular file).
pub fn flush_buffers(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, BLKFLSBUF).map(|_| ())
}

/// `BLKRRPART`: makes the kernel read the disk's partition table again
/// (refused while one of its partitions is in use, and on a regular file).
pub fn reread_partitions(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, BLKRRPART).map(|_| ())
}

/// `LOOP_CTL_GET_FREE` on `/dev/loop-control`: the number of a free loop
/// device (`/dev/loop<n>`).
pub fn loop_get_free(control: impl AsFd) -> io::Result<u32> {
    ioctl::none(control, LOOP_CTL_GET_FREE).map(|n| n as u32)
}

/// `LOOP_SET_FD`: makes the loop device `dev` read `file`.
pub fn loop_set_fd(dev: impl AsFd, file: impl AsFd) -> io::Result<()> {
    ioctl::loop_set_fd(dev, file)
}

/// `LOOP_CLR_FD`: detaches the loop device's file.
pub fn loop_clear_fd(dev: impl AsFd) -> io::Result<()> {
    ioctl::none(dev, LOOP_CLR_FD).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_fail_cleanly_on_a_regular_file() {
        assert_eq!(BLKFLSBUF, 0x1261);
        let file = tempfile::tempfile().unwrap();
        assert!(flush_buffers(&file).is_err());
        assert_eq!(BLKRRPART, 0x125F);
        assert!(reread_partitions(&file).is_err());
        assert!(loop_get_free(&file).is_err());
        assert!(loop_clear_fd(&file).is_err());
        assert!(loop_set_fd(&file, &file).is_err());
    }
}
