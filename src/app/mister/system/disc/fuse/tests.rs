use super::*;

/// The file contents of the tests: each byte is its offset's low byte,
/// plus the inode.
struct Pattern;

impl Contents for Pattern {
    fn read(&self, ino: u64, offset: u64, out: &mut [u8]) -> Result<usize, i32> {
        if ino == 99 {
            return Err(libc::EIO);
        }
        for (i, b) in out.iter_mut().enumerate() {
            *b = (offset + i as u64 + ino).to_le_bytes()[0];
        }
        Ok(out.len())
    }
}

fn server() -> (Server<Pattern>, u64, u64) {
    let mut tree = Tree::default();
    let folder = tree.add(ROOT, "SLUS-00594", None);
    let file = tree.add(folder, "SLUS-00594.bin", Some(10_000));
    (Server::new(tree, Pattern), folder, file)
}

fn request(opcode: u32, nodeid: u64, body: &[u8]) -> Vec<u8> {
    let header = InHeader {
        len: u32::try_from(size_of::<InHeader>() + body.len()).unwrap(),
        opcode,
        unique: 77,
        nodeid,
        ..InHeader::default()
    };
    let mut r = bytemuck::bytes_of(&header).to_vec();
    r.extend_from_slice(body);
    r
}

/// The reply's error and body.
fn call(s: &Server<Pattern>, opcode: u32, nodeid: u64, body: &[u8]) -> (i32, Vec<u8>) {
    let mut reply = vec![0u8; REPLY_BUFFER];
    let n = s
        .handle(&request(opcode, nodeid, body), &mut reply)
        .unwrap();
    let header: OutHeader = read_pod(&reply, 0).unwrap();
    assert_eq!(header.len as usize, n);
    assert_eq!(header.unique, 77);
    (header.error, reply[size_of::<OutHeader>()..n].to_vec())
}

fn read_in(offset: u64, size: u32) -> Vec<u8> {
    bytemuck::bytes_of(&ReadIn {
        fh: 0,
        offset,
        size,
        ..ReadIn::default()
    })
    .to_vec()
}

#[test]
fn structures_have_the_kernel_sizes() {
    assert_eq!(size_of::<InHeader>(), 40);
    assert_eq!(size_of::<OutHeader>(), 16);
    assert_eq!(size_of::<InitOut>(), 64);
    assert_eq!(size_of::<Attr>(), 88);
    assert_eq!(size_of::<EntryOut>(), 128);
    assert_eq!(size_of::<AttrOut>(), 104);
    assert_eq!(size_of::<OpenOut>(), 16);
    assert_eq!(size_of::<ReadIn>(), 40);
    assert_eq!(size_of::<Kstatfs>(), 80);
    assert_eq!(size_of::<DirentHeader>(), 24);
}

#[test]
fn init_answers_the_kernel_version() {
    let (s, _, _) = server();
    let init = |major, minor| {
        let body = bytemuck::bytes_of(&InitIn {
            major,
            minor,
            ..InitIn::default()
        })
        .to_vec();
        call(&s, INIT, 0, &body)
    };
    let (e, body) = init(7, 45);
    assert_eq!(e, 0);
    let out: InitOut = read_pod(&body, 0).unwrap();
    assert_eq!((out.major, out.minor), (7, 31));
    let (_, body) = init(7, 26);
    assert_eq!(read_pod::<InitOut>(&body, 0).unwrap().minor, 26);
    assert_eq!(init(8, 0).0, -libc::EPROTO);
    assert_eq!(call(&s, INIT, 0, &[1, 2]).0, -libc::EINVAL);
}

#[test]
fn lookup_and_attributes() {
    let (s, folder, file) = server();
    let (e, body) = call(&s, LOOKUP, ROOT, b"SLUS-00594\0");
    assert_eq!(e, 0);
    let entry: EntryOut = read_pod(&body, 0).unwrap();
    assert_eq!(entry.nodeid, folder);
    assert_eq!(entry.attr.mode, libc::S_IFDIR | 0o555);
    let (_, body) = call(&s, LOOKUP, folder, b"SLUS-00594.bin\0");
    let entry: EntryOut = read_pod(&body, 0).unwrap();
    assert_eq!(entry.nodeid, file);
    assert_eq!(entry.attr.size, 10_000);
    assert_eq!(entry.attr.blocks, 20);
    assert_eq!(entry.attr.mode, libc::S_IFREG | 0o444);
    assert_eq!(entry.entry_valid, VALID_SECONDS);
    assert_eq!(call(&s, LOOKUP, folder, b"cd_bios.rom\0").0, -libc::ENOENT);
    assert_eq!(call(&s, LOOKUP, file, b"x\0").0, -libc::ENOTDIR);
    assert_eq!(call(&s, LOOKUP, 50, b"x\0").0, -libc::ENOENT);

    let (e, body) = call(&s, GETATTR, file, &[0; 16]);
    assert_eq!(e, 0);
    assert_eq!(read_pod::<AttrOut>(&body, 0).unwrap().attr.size, 10_000);
    let (_, body) = call(&s, GETATTR, ROOT, &[0; 16]);
    assert_eq!(read_pod::<AttrOut>(&body, 0).unwrap().attr.ino, ROOT);
    assert_eq!(call(&s, GETATTR, 50, &[0; 16]).0, -libc::ENOENT);
}

#[test]
fn open_and_read() {
    let (s, folder, file) = server();
    let open = |ino, flags: i32, opcode| {
        let body = bytemuck::bytes_of(&OpenIn {
            flags: flags.cast_unsigned(),
            open_flags: 0,
        })
        .to_vec();
        call(&s, opcode, ino, &body)
    };
    let (e, body) = open(file, libc::O_RDONLY, OPEN);
    assert_eq!(e, 0);
    let out: OpenOut = read_pod(&body, 0).unwrap();
    assert_eq!(out.open_flags, FOPEN_DIRECT_IO);
    assert_eq!(open(file, libc::O_RDWR, OPEN).0, -libc::EROFS);
    assert_eq!(open(folder, libc::O_RDONLY, OPEN).0, -libc::EISDIR);
    assert_eq!(open(file, libc::O_RDONLY, OPENDIR).0, -libc::ENOTDIR);
    let (e, body) = open(folder, libc::O_RDONLY, OPENDIR);
    assert_eq!(e, 0);
    assert_eq!(read_pod::<OpenOut>(&body, 0).unwrap().open_flags, 0);

    let (e, body) = call(&s, READ, file, &read_in(2352, 4096));
    assert_eq!(e, 0);
    assert_eq!(body.len(), 4096);
    assert_eq!(body[0], (2352 + file).to_le_bytes()[0]);
    // the end of the file, and past it
    let (_, body) = call(&s, READ, file, &read_in(9_000, 4096));
    assert_eq!(body.len(), 1000);
    let (e, body) = call(&s, READ, file, &read_in(10_000, 4096));
    assert_eq!((e, body.len()), (0, 0));
    // never more than the buffer holds
    let (_, body) = call(&s, READ, file, &read_in(0, 1 << 30));
    assert_eq!(body.len(), 10_000);
    assert_eq!(call(&s, READ, folder, &read_in(0, 10)).0, -libc::EISDIR);
    assert_eq!(call(&s, READ, file, &[0; 8]).0, -libc::EINVAL);
}

#[test]
fn a_contents_error_is_the_reply_error() {
    let mut tree = Tree::default();
    for n in 0..98 {
        tree.add(ROOT, &format!("f{n}"), Some(10));
    }
    let s = Server::new(tree, Pattern);
    assert_eq!(s.tree.node(99).unwrap().name, "f97");
    assert_eq!(call(&s, READ, 99, &read_in(0, 10)).0, -libc::EIO);
}

#[test]
fn readdir_lists_the_folder_from_an_offset() {
    let (s, folder, file) = server();
    let entries = |ino, offset, size| {
        let (e, body) = call(&s, READDIR, ino, &read_in(offset, size));
        assert_eq!(e, 0);
        let mut out = Vec::new();
        let mut at = 0;
        while at < body.len() {
            let d: DirentHeader = read_pod(&body, at).unwrap();
            let name = &body[at + 24..at + 24 + d.namelen as usize];
            out.push((
                d.ino,
                d.off,
                d.kind,
                String::from_utf8(name.to_vec()).unwrap(),
            ));
            at += (24 + d.namelen as usize).next_multiple_of(8);
        }
        out
    };
    let all = entries(folder, 0, 4096);
    let dt = |k: u8| u32::from(k);
    assert_eq!(
        all,
        [
            (folder, 1, dt(libc::DT_DIR), ".".to_owned()),
            (ROOT, 2, dt(libc::DT_DIR), "..".to_owned()),
            (file, 3, dt(libc::DT_REG), "SLUS-00594.bin".to_owned()),
        ]
    );
    assert_eq!(entries(folder, 2, 4096), all[2..]);
    assert!(entries(folder, 3, 4096).is_empty());
    // only what fits
    assert_eq!(entries(folder, 0, 64).len(), 2);
    assert_eq!(entries(folder, 0, 63).len(), 1);
    assert_eq!(entries(ROOT, 0, 4096)[2].3, "SLUS-00594");
    assert_eq!(call(&s, READDIR, file, &read_in(0, 100)).0, -libc::ENOTDIR);
}

#[test]
fn the_other_requests() {
    let (s, _, file) = server();
    let mut reply = vec![0u8; REPLY_BUFFER];
    for opcode in [FORGET, BATCH_FORGET, INTERRUPT] {
        assert!(
            s.handle(&request(opcode, file, &[0; 8]), &mut reply)
                .is_none()
        );
    }
    assert!(s.handle(&[1, 2, 3], &mut reply).is_none());
    for opcode in [ACCESS, FLUSH, RELEASE, RELEASEDIR, DESTROY] {
        assert_eq!(call(&s, opcode, file, &[0; 16]), (0, vec![]));
    }
    let (e, body) = call(&s, STATFS, ROOT, &[]);
    assert_eq!(e, 0);
    assert_eq!(read_pod::<Kstatfs>(&body, 0).unwrap().namelen, 255);
    // GETXATTR
    assert_eq!(call(&s, 22, file, &[0; 8]).0, -libc::ENOSYS);
}
