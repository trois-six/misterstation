//! A small read-only FUSE file system served from `/dev/fuse` (the kernel
//! protocol, `linux/fuse.h`, version 7): a fixed tree of folders and files
//! whose bytes come from a [`Contents`]. Pure Rust on `rustix`: no
//! `libfuse`, no `fusermount` (MiSTerStation runs as root on a MiSTer and
//! mounts with `mount(2)`), no `unsafe`.
//!
//! The requests answered: `INIT`, `LOOKUP`, `GETATTR`, `OPEN`, `READ`,
//! `OPENDIR`, `READDIR`, `STATFS`, `ACCESS`, `FLUSH`, `RELEASE`,
//! `RELEASEDIR`, `DESTROY`; `FORGET`, `BATCH_FORGET` and `INTERRUPT` get no
//! answer (the protocol's rule); anything else is `ENOSYS` (the kernel
//! does not ask again). Files are opened with `FOPEN_DIRECT_IO`: every
//! read comes here at the reader's own size, and the kernel's page cache
//! does not grow with a 700 MB disc. Nothing is writable (`EROFS`).
//!
//! One thread serves the requests ([`run`]): it sleeps in `poll(2)` on the
//! device and a stop `eventfd`, reads one request into a buffer allocated
//! once, answers it with one `write(2)`. Closing the device (the thread's
//! end) aborts the connection: a process still reading gets `ENOTCONN`.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use rustix::io::Errno;

use crate::core::sys::{self, EventFd};

const LOOKUP: u32 = 1;
const FORGET: u32 = 2;
const GETATTR: u32 = 3;
const OPEN: u32 = 14;
const READ: u32 = 15;
const STATFS: u32 = 17;
const RELEASE: u32 = 18;
const FLUSH: u32 = 25;
const INIT: u32 = 26;
const OPENDIR: u32 = 27;
const READDIR: u32 = 28;
const RELEASEDIR: u32 = 29;
const ACCESS: u32 = 34;
const INTERRUPT: u32 = 36;
const DESTROY: u32 = 38;
const BATCH_FORGET: u32 = 42;

/// `FUSE_KERNEL_VERSION`.
const MAJOR: u32 = 7;
/// The minor version answered (at most the kernel's): 7.31, whose
/// structures this module uses.
const MINOR: u32 = 31;
/// `FOPEN_DIRECT_IO`.
const FOPEN_DIRECT_IO: u32 = 1;
/// `FUSE_ROOT_ID`.
pub const ROOT: u64 = 1;
/// The most a `READ` asks for (`max_read`, and the kernel's default 32
/// pages a request).
pub const MAX_READ: usize = 128 * 1024;
/// The request buffer (`FUSE_MIN_READ_BUFFER` is 8192; requests here are
/// small).
const REQUEST_BUFFER: usize = 16 * 1024;
/// How long the kernel keeps names and attributes (they never change).
const VALID_SECONDS: u64 = 3600;
/// `st_blksize`: what a reader's `stdio` buffers.
const BLOCK_SIZE: u32 = 4096;

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct InHeader {
    len: u32,
    opcode: u32,
    unique: u64,
    nodeid: u64,
    uid: u32,
    gid: u32,
    pid: u32,
    total_extlen: u16,
    padding: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct OutHeader {
    len: u32,
    error: i32,
    unique: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct InitIn {
    major: u32,
    minor: u32,
    max_readahead: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct InitOut {
    major: u32,
    minor: u32,
    max_readahead: u32,
    flags: u32,
    max_background: u16,
    congestion_threshold: u16,
    max_write: u32,
    time_gran: u32,
    max_pages: u16,
    map_alignment: u16,
    flags2: u32,
    unused: [u32; 7],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Attr {
    ino: u64,
    size: u64,
    blocks: u64,
    atime: u64,
    mtime: u64,
    ctime: u64,
    atimensec: u32,
    mtimensec: u32,
    ctimensec: u32,
    mode: u32,
    nlink: u32,
    uid: u32,
    gid: u32,
    rdev: u32,
    blksize: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct EntryOut {
    nodeid: u64,
    generation: u64,
    entry_valid: u64,
    attr_valid: u64,
    entry_valid_nsec: u32,
    attr_valid_nsec: u32,
    attr: Attr,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct AttrOut {
    attr_valid: u64,
    attr_valid_nsec: u32,
    dummy: u32,
    attr: Attr,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct OpenIn {
    flags: u32,
    open_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct OpenOut {
    fh: u64,
    open_flags: u32,
    backing_id: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct ReadIn {
    fh: u64,
    offset: u64,
    size: u32,
    read_flags: u32,
    lock_owner: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Kstatfs {
    blocks: u64,
    bfree: u64,
    bavail: u64,
    files: u64,
    ffree: u64,
    bsize: u32,
    namelen: u32,
    frsize: u32,
    padding: u32,
    spare: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct DirentHeader {
    ino: u64,
    off: u64,
    namelen: u32,
    kind: u32,
}

/// A folder or file of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// Its folder's inode ([`ROOT`] for the top).
    pub parent: u64,
    /// A file's size; `None` for a folder.
    pub size: Option<u64>,
}

/// The file system's fixed tree: node `i` is inode `i + 2` (the root is
/// [`ROOT`], an unnamed folder).
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// Adds a folder or file; returns its inode.
    pub fn add(&mut self, parent: u64, name: &str, size: Option<u64>) -> u64 {
        self.nodes.push(Node {
            name: name.to_owned(),
            parent,
            size,
        });
        self.nodes.len() as u64 + 1
    }

    fn node(&self, ino: u64) -> Option<&Node> {
        self.nodes.get(usize::try_from(ino.checked_sub(2)?).ok()?)
    }

    /// The size of inode `ino` (`None` for a folder); `ENOENT` when there
    /// is no such inode.
    fn size(&self, ino: u64) -> Result<Option<u64>, i32> {
        if ino == ROOT {
            return Ok(None);
        }
        self.node(ino).map(|n| n.size).ok_or(libc::ENOENT)
    }

    fn children(&self, parent: u64) -> impl Iterator<Item = (u64, &Node)> {
        self.nodes
            .iter()
            .enumerate()
            .filter(move |(_, n)| n.parent == parent)
            .map(|(i, n)| (i as u64 + 2, n))
    }
}

/// Where the files' bytes come from.
pub trait Contents: Send + Sync {
    /// Fills `out` with the bytes of file `ino` from `offset` (`out` ends
    /// at the file's end or before); the bytes read.
    ///
    /// # Errors
    ///
    /// An `errno` value (`EIO`...).
    fn read(&self, ino: u64, offset: u64, out: &mut [u8]) -> Result<usize, i32>;
}

/// The protocol, without the device (tests feed it requests).
pub struct Server<C: Contents> {
    pub tree: Tree,
    pub contents: C,
    uid: u32,
    gid: u32,
}

impl<C: Contents> Server<C> {
    pub fn new(tree: Tree, contents: C) -> Self {
        Self {
            tree,
            contents,
            uid: rustix::process::geteuid().as_raw(),
            gid: rustix::process::getegid().as_raw(),
        }
    }

    fn attr(&self, ino: u64, size: Option<u64>) -> Attr {
        let (mode, nlink, size) = match size {
            None => (libc::S_IFDIR | 0o555, 2, 0),
            Some(size) => (libc::S_IFREG | 0o444, 1, size),
        };
        Attr {
            ino,
            size,
            blocks: size.div_ceil(512),
            mode,
            nlink,
            uid: self.uid,
            gid: self.gid,
            blksize: BLOCK_SIZE,
            ..Attr::default()
        }
    }

    /// Answers `request` into `reply`; the reply's length, `None` when the
    /// request gets no answer.
    pub fn handle(&self, request: &[u8], reply: &mut [u8]) -> Option<usize> {
        let header: InHeader = read_pod(request, 0)?;
        let body = request
            .get(size_of::<InHeader>()..(header.len as usize).min(request.len()))
            .unwrap_or_default();
        let out = &mut reply[size_of::<OutHeader>()..];
        let result = match header.opcode {
            FORGET | BATCH_FORGET | INTERRUPT => return None,
            INIT => Self::init(body, out),
            LOOKUP => self.lookup(header.nodeid, body, out),
            GETATTR => self.tree.size(header.nodeid).and_then(|size| {
                put(
                    out,
                    &AttrOut {
                        attr_valid: VALID_SECONDS,
                        attr: self.attr(header.nodeid, size),
                        ..AttrOut::default()
                    },
                )
            }),
            OPEN | OPENDIR => self.open(header.opcode, header.nodeid, body, out),
            READ => self.read(header.nodeid, body, out),
            READDIR => self.readdir(header.nodeid, body, out),
            STATFS => put(
                out,
                &Kstatfs {
                    bsize: BLOCK_SIZE,
                    frsize: BLOCK_SIZE,
                    namelen: 255,
                    ..Kstatfs::default()
                },
            ),
            ACCESS | FLUSH | RELEASE | RELEASEDIR | DESTROY => Ok(0),
            _ => Err(libc::ENOSYS),
        };
        let (error, len) = match result {
            Ok(n) => (0, n),
            Err(e) => (-e, 0),
        };
        let total = size_of::<OutHeader>() + len;
        let out_header = OutHeader {
            len: u32::try_from(total).unwrap_or(u32::MAX),
            error,
            unique: header.unique,
        };
        reply[..size_of::<OutHeader>()].copy_from_slice(bytemuck::bytes_of(&out_header));
        Some(total)
    }

    fn init(body: &[u8], out: &mut [u8]) -> Result<usize, i32> {
        let init: InitIn = read_pod(body, 0).ok_or(libc::EINVAL)?;
        if init.major != MAJOR {
            log::error!("FUSE: kernel protocol {}.{}", init.major, init.minor);
            return Err(libc::EPROTO);
        }
        put(
            out,
            &InitOut {
                major: MAJOR,
                minor: init.minor.min(MINOR),
                max_write: 4096,
                time_gran: 1,
                ..InitOut::default()
            },
        )
    }

    fn lookup(&self, parent: u64, body: &[u8], out: &mut [u8]) -> Result<usize, i32> {
        if self.tree.size(parent)?.is_some() {
            return Err(libc::ENOTDIR);
        }
        let name = body.split(|&b| b == 0).next().unwrap_or_default();
        let (ino, node) = self
            .tree
            .children(parent)
            .find(|(_, n)| n.name.as_bytes() == name)
            .ok_or(libc::ENOENT)?;
        put(
            out,
            &EntryOut {
                nodeid: ino,
                entry_valid: VALID_SECONDS,
                attr_valid: VALID_SECONDS,
                attr: self.attr(ino, node.size),
                ..EntryOut::default()
            },
        )
    }

    fn open(&self, opcode: u32, ino: u64, body: &[u8], out: &mut [u8]) -> Result<usize, i32> {
        let open: OpenIn = read_pod(body, 0).ok_or(libc::EINVAL)?;
        let size = self.tree.size(ino)?;
        if open.flags & libc::O_ACCMODE as u32 != libc::O_RDONLY as u32 {
            return Err(libc::EROFS);
        }
        match (opcode, size) {
            (OPEN, None) => Err(libc::EISDIR),
            (OPENDIR, Some(_)) => Err(libc::ENOTDIR),
            _ => put(
                out,
                &OpenOut {
                    fh: ino,
                    open_flags: if opcode == OPEN { FOPEN_DIRECT_IO } else { 0 },
                    backing_id: 0,
                },
            ),
        }
    }

    fn read(&self, ino: u64, body: &[u8], out: &mut [u8]) -> Result<usize, i32> {
        let read: ReadIn = read_pod(body, 0).ok_or(libc::EINVAL)?;
        let size = self.tree.size(ino)?.ok_or(libc::EISDIR)?;
        if read.offset >= size {
            return Ok(0);
        }
        let want = (read.size as usize)
            .min(out.len())
            .min(usize::try_from(size - read.offset).unwrap_or(usize::MAX));
        self.contents.read(ino, read.offset, &mut out[..want])
    }

    fn readdir(&self, ino: u64, body: &[u8], out: &mut [u8]) -> Result<usize, i32> {
        let read: ReadIn = read_pod(body, 0).ok_or(libc::EINVAL)?;
        if self.tree.size(ino)?.is_some() {
            return Err(libc::ENOTDIR);
        }
        let parent = if ino == ROOT {
            ROOT
        } else {
            self.tree.node(ino).map_or(ROOT, |n| n.parent)
        };
        let entries = [(ino, ".", None), (parent, "..", None)].into_iter().chain(
            self.tree
                .children(ino)
                .map(|(i, n)| (i, n.name.as_str(), n.size)),
        );
        let limit = (read.size as usize).min(out.len());
        let mut at = 0;
        for (index, (child, name, size)) in entries
            .enumerate()
            .skip(usize::try_from(read.offset).unwrap_or(usize::MAX))
        {
            let record = size_of::<DirentHeader>() + name.len();
            let padded = record.next_multiple_of(8);
            if at + padded > limit {
                break;
            }
            let dirent = DirentHeader {
                ino: child,
                off: index as u64 + 1,
                namelen: u32::try_from(name.len()).unwrap_or(u32::MAX),
                kind: u32::from(if size.is_some() {
                    libc::DT_REG
                } else {
                    libc::DT_DIR
                }),
            };
            out[at..at + size_of::<DirentHeader>()].copy_from_slice(bytemuck::bytes_of(&dirent));
            out[at + size_of::<DirentHeader>()..at + record].copy_from_slice(name.as_bytes());
            out[at + record..at + padded].fill(0);
            at += padded;
        }
        Ok(at)
    }
}

/// A `T` at `at` in `bytes`, if they hold one.
fn read_pod<T: Pod>(bytes: &[u8], at: usize) -> Option<T> {
    bytes
        .get(at..at + size_of::<T>())
        .map(bytemuck::pod_read_unaligned)
}

/// Writes `value` at the start of `out`; its size.
fn put<T: Pod>(out: &mut [u8], value: &T) -> Result<usize, i32> {
    let bytes = bytemuck::bytes_of(value);
    out.get_mut(..bytes.len())
        .ok_or(libc::EIO)?
        .copy_from_slice(bytes);
    Ok(bytes.len())
}

/// The size of the reply buffer [`run`] needs.
pub const REPLY_BUFFER: usize = size_of::<OutHeader>() + MAX_READ;

/// Opens `/dev/fuse` and mounts a read-only FUSE file system served
/// through it at `target` (an existing folder); returns the device, which
/// [`run`] then serves.
///
/// # Errors
///
/// The device cannot be opened (no FUSE in the kernel), or the mount is
/// refused.
pub fn mount(target: &Path) -> io::Result<OwnedFd> {
    let fd = rustix::fs::open(
        "/dev/fuse",
        rustix::fs::OFlags::RDWR | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )?;
    let options = format!(
        "fd={},rootmode=40000,user_id={},group_id={},max_read={MAX_READ}",
        std::os::fd::AsRawFd::as_raw_fd(&fd),
        rustix::process::geteuid().as_raw(),
        rustix::process::getegid().as_raw(),
    );
    let options =
        CString::new(options).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    rustix::mount::mount(
        "misterstation",
        target,
        "fuse",
        rustix::mount::MountFlags::RDONLY
            | rustix::mount::MountFlags::NOSUID
            | rustix::mount::MountFlags::NODEV
            | rustix::mount::MountFlags::NOEXEC,
        options.as_c_str(),
    )?;
    Ok(fd)
}

/// Unmounts `target` (lazily: a file still open keeps it until closed).
///
/// # Errors
///
/// Nothing is mounted there, or the unmount is refused.
pub fn unmount(target: &Path) -> io::Result<()> {
    rustix::mount::unmount(target, rustix::mount::UnmountFlags::DETACH).map_err(io::Error::from)
}

/// Serves the file system mounted on `device` until `stop` is signalled
/// or the file system is unmounted.
pub fn run<C: Contents>(device: &OwnedFd, stop: &EventFd, server: &Server<C>) {
    let mut request = vec![0u8; REQUEST_BUFFER];
    let mut reply = vec![0u8; REPLY_BUFFER];
    loop {
        let mut fds = [sys::poll_entry(device), sys::poll_entry(stop)];
        match sys::poll(&mut fds, -1) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                log::error!("FUSE: poll: {e}");
                return;
            }
        }
        if fds[1].revents != 0 {
            return;
        }
        let n = match rustix::io::read(device, &mut request) {
            Ok(n) => n,
            // an interrupted request, or nothing yet
            Err(Errno::NOENT | Errno::INTR | Errno::AGAIN) => continue,
            // unmounted
            Err(Errno::NODEV) => return,
            Err(e) => {
                log::error!("FUSE: read: {}", io::Error::from(e));
                return;
            }
        };
        if let Some(len) = server.handle(&request[..n], &mut reply) {
            write_reply(device.as_fd(), &reply[..len]);
        }
    }
}

fn write_reply(device: BorrowedFd<'_>, reply: &[u8]) {
    match rustix::io::write(device, reply) {
        // NOENT: the request was interrupted meanwhile
        Ok(_) | Err(Errno::NOENT) => {}
        Err(e) => log::error!("FUSE: write: {}", io::Error::from(e)),
    }
}

#[cfg(test)]
mod tests;
