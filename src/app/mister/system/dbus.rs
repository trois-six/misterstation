//! A minimal D-Bus client (not part of ES), for BlueZ.
//!
//! The study (`docs/research/mister-system.md`, "Bluetooth") rejected
//! `zbus` (+1.1 MB and an async executor) and libdbus-based crates (C),
//! and asked for this in-tree client instead:
//!
//! * [`Connection`]: a Unix stream socket to the system bus
//!   (`/run/dbus/system_bus_socket`, or `DBUS_SYSTEM_BUS_ADDRESS`),
//!   `AUTH EXTERNAL` with the effective uid, then `Hello`. Writes block with
//!   a [`WRITE_TIMEOUT`]; reads never block ([`Connection::read`] takes what
//!   the socket has, for a worker sleeping in `poll(2)` on
//!   [`Connection::as_fd`]). [`Connection::call`] is a blocking call with a
//!   deadline, for the connection setup and tests only.
//! * [`Message`]: the four message types, marshalled little-endian,
//!   unmarshalled in either byte order.
//! * [`Value`]: every D-Bus type (`y b n q i u x t d s o g h v a ( ) { }`;
//!   `ay` is kept as [`Value::Bytes`]).
//!
//! The unmarshaller parses data written by another process (the bus,
//! bluetoothd) for a process running as root, so it is strict and bounded:
//! every length and offset is checked, padding must be zero, strings must
//! be UTF-8 without NUL, signatures and object paths are validated,
//! containers nest at most [`MAX_DEPTH`] deep (variants included), and a
//! message is at most [`MAX_MESSAGE`] bytes (larger ones are read and
//! dropped without being buffered). A malformed message is logged and
//! dropped; only a broken frame header closes the connection. It is
//! fuzz-tested in the unit tests (mutated real messages, random bytes) and
//! property-tested (random values round-trip).
//!
//! Cost: nothing until a Bluetooth menu opens a [`Connection`]. Then one
//! socket and a receive buffer that grows to the largest message seen
//! (2 to 20 KB for BlueZ's `GetManagedObjects`, estimate).

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// The system bus socket of MiSTer Linux (`<listen>` in
/// `/usr/share/dbus-1/system.conf`) and libdbus's default.
pub const SYSTEM_BUS_SOCKET: &str = "/run/dbus/system_bus_socket";
/// Environment variable overriding the system bus address, as libdbus.
pub const SYSTEM_BUS_ADDRESS_ENV: &str = "DBUS_SYSTEM_BUS_ADDRESS";

/// Largest message accepted. The specification allows 128 MiB; BlueZ's
/// largest replies are tens of KB. Bigger messages are skipped.
pub const MAX_MESSAGE: usize = 1 << 20;
/// Deepest container nesting accepted (arrays, structs, dict entries and
/// variants together). The specification allows 64; BlueZ never goes past
/// 7 (`a{oa{sa{sv}}}` holding `a{qv}` holding `ay`). Bounds the recursion.
pub const MAX_DEPTH: usize = 32;
/// Longest signature (specification).
const MAX_SIGNATURE: usize = 255;
/// Longest array in bytes (specification: 64 MiB).
const MAX_ARRAY: usize = 1 << 26;
/// Deepest array or struct nesting inside one signature (specification).
const MAX_SIGNATURE_DEPTH: usize = 32;

/// Time allowed for the authentication handshake.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Time allowed for writing one message.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest authentication line accepted from the bus.
const MAX_AUTH_LINE: usize = 512;
/// Bytes asked from the socket per `recv`.
const READ_CHUNK: usize = 16 * 1024;

/// The bus itself.
pub const BUS_NAME: &str = "org.freedesktop.DBus";
pub const BUS_PATH: &str = "/org/freedesktop/DBus";
pub const BUS_INTERFACE: &str = "org.freedesktop.DBus";
/// Standard interfaces.
pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
pub const INTROSPECTABLE: &str = "org.freedesktop.DBus.Introspectable";
pub const PEER: &str = "org.freedesktop.DBus.Peer";
/// Standard error names.
pub const ERROR_UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
pub const ERROR_ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
pub const ERROR_INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
pub const ERROR_NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

/// Header flag: no reply is expected.
pub const FLAG_NO_REPLY_EXPECTED: u8 = 0x1;

/// A D-Bus failure.
#[derive(Debug)]
pub enum Error {
    /// Socket error.
    Io(io::Error),
    /// The bus refused the authentication, or answered nonsense.
    Auth(String),
    /// Bytes received that are not a valid message.
    Malformed(&'static str),
    /// A value of ours that does not fit its signature (a bug).
    Invalid(&'static str),
    /// An error reply.
    Remote { name: String, message: String },
    /// No reply (or the write did not complete) in time.
    Timeout,
    /// The bus closed the connection.
    Closed,
}

impl Error {
    /// The D-Bus error name of a [`Error::Remote`].
    pub fn remote_name(&self) -> Option<&str> {
        match self {
            Error::Remote { name, .. } => Some(name),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "D-Bus I/O error: {e}"),
            Error::Auth(s) => write!(f, "D-Bus authentication failed: {s}"),
            Error::Malformed(s) => write!(f, "malformed D-Bus message: {s}"),
            Error::Invalid(s) => write!(f, "invalid D-Bus value: {s}"),
            Error::Remote { name, message } if message.is_empty() => f.write_str(name),
            Error::Remote { name, message } => write!(f, "{name}: {message}"),
            Error::Timeout => f.write_str("D-Bus timeout"),
            Error::Closed => f.write_str("D-Bus connection closed"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Error::Timeout,
            _ => Error::Io(e),
        }
    }
}

/// A D-Bus result.
pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------------------
// Signatures

/// Whether `c` is a basic type code (allowed as a dict key).
fn is_basic(c: u8) -> bool {
    matches!(
        c,
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b's' | b'o' | b'g' | b'h'
    )
}

/// Alignment of the type starting with `c`.
fn alignment(c: u8) -> usize {
    match c {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

/// End (exclusive) of the single complete type starting at `sig[i]`,
/// checking it.
fn complete_type_end(sig: &[u8], i: usize, arrays: usize, structs: usize) -> Result<usize> {
    let bad = Error::Malformed("invalid signature");
    let Some(&c) = sig.get(i) else {
        return Err(bad);
    };
    match c {
        c if is_basic(c) || c == b'v' => Ok(i + 1),
        b'a' => {
            if arrays >= MAX_SIGNATURE_DEPTH {
                return Err(Error::Malformed("signature nests too deep"));
            }
            if sig.get(i + 1) == Some(&b'{') {
                if structs >= MAX_SIGNATURE_DEPTH {
                    return Err(Error::Malformed("signature nests too deep"));
                }
                match sig.get(i + 2) {
                    Some(&k) if is_basic(k) => {}
                    _ => return Err(bad),
                }
                let end = complete_type_end(sig, i + 3, arrays + 1, structs + 1)?;
                if sig.get(end) == Some(&b'}') {
                    Ok(end + 1)
                } else {
                    Err(bad)
                }
            } else {
                complete_type_end(sig, i + 1, arrays + 1, structs)
            }
        }
        b'(' => {
            if structs >= MAX_SIGNATURE_DEPTH {
                return Err(Error::Malformed("signature nests too deep"));
            }
            let mut j = i + 1;
            if sig.get(j) == Some(&b')') {
                return Err(bad);
            }
            loop {
                match sig.get(j) {
                    None => return Err(bad),
                    Some(b')') => return Ok(j + 1),
                    Some(_) => j = complete_type_end(sig, j, arrays, structs + 1)?,
                }
            }
        }
        _ => Err(bad),
    }
}

/// Checks a signature: a sequence of complete types, at most 255 bytes.
pub fn validate_signature(sig: &[u8]) -> Result<()> {
    if sig.len() > MAX_SIGNATURE {
        return Err(Error::Malformed("signature too long"));
    }
    let mut i = 0;
    while i < sig.len() {
        i = complete_type_end(sig, i, 0, 0)?;
    }
    Ok(())
}

/// Checks a variant's signature: exactly one complete type.
fn validate_single(sig: &[u8]) -> Result<()> {
    validate_signature(sig)?;
    if sig.is_empty() || complete_type_end(sig, 0, 0, 0)? != sig.len() {
        return Err(Error::Malformed("variant signature is not one type"));
    }
    Ok(())
}

/// Whether `path` is a valid object path.
pub fn is_object_path(path: &str) -> bool {
    let b = path.as_bytes();
    if b == b"/" {
        return true;
    }
    if b.first() != Some(&b'/') || b.last() == Some(&b'/') {
        return false;
    }
    b[1..]
        .split(|&c| c == b'/')
        .all(|seg| !seg.is_empty() && seg.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_'))
}

// ---------------------------------------------------------------------------
// Values

/// A D-Bus value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(f64),
    Str(String),
    ObjectPath(String),
    Signature(String),
    /// A file-descriptor index (`h`). This client never passes descriptors.
    UnixFd(u32),
    Variant(Box<Value>),
    /// `ay`.
    Bytes(Vec<u8>),
    /// Any other array: element signature, items. Dictionaries are arrays
    /// of [`Value::Entry`] (element signature `{..}`).
    Array(Box<str>, Vec<Value>),
    /// A dict entry: key, value.
    Entry(Box<(Value, Value)>),
    Struct(Vec<Value>),
}

impl Value {
    /// Appends this value's signature to `out`.
    pub fn signature(&self, out: &mut String) {
        let c = match self {
            Value::Byte(_) => 'y',
            Value::Bool(_) => 'b',
            Value::I16(_) => 'n',
            Value::U16(_) => 'q',
            Value::I32(_) => 'i',
            Value::U32(_) => 'u',
            Value::I64(_) => 'x',
            Value::U64(_) => 't',
            Value::Double(_) => 'd',
            Value::Str(_) => 's',
            Value::ObjectPath(_) => 'o',
            Value::Signature(_) => 'g',
            Value::UnixFd(_) => 'h',
            Value::Variant(_) => 'v',
            Value::Bytes(_) => {
                out.push_str("ay");
                return;
            }
            Value::Array(elem, _) => {
                out.push('a');
                out.push_str(elem);
                return;
            }
            Value::Entry(kv) => {
                out.push('{');
                kv.0.signature(out);
                kv.1.signature(out);
                out.push('}');
                return;
            }
            Value::Struct(fields) => {
                out.push('(');
                for f in fields {
                    f.signature(out);
                }
                out.push(')');
                return;
            }
        };
        out.push(c);
    }

    /// A string.
    pub fn str(s: impl Into<String>) -> Self {
        Value::Str(s.into())
    }

    /// An object path.
    pub fn path(s: impl Into<String>) -> Self {
        Value::ObjectPath(s.into())
    }

    /// A variant holding `v`.
    pub fn variant(v: Value) -> Self {
        Value::Variant(Box::new(v))
    }

    /// An `a{sv}` dictionary.
    pub fn dict_sv<'a>(entries: impl IntoIterator<Item = (&'a str, Value)>) -> Self {
        Value::Array(
            "{sv}".into(),
            entries
                .into_iter()
                .map(|(k, v)| Value::Entry(Box::new((Value::str(k), Value::variant(v)))))
                .collect(),
        )
    }

    /// The text of a string, object path or signature.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::ObjectPath(s) | Value::Signature(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_u8(&self) -> Option<u8> {
        match self {
            Value::Byte(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i16(&self) -> Option<i16> {
        match self {
            Value::I16(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_u16(&self) -> Option<u16> {
        match self {
            Value::U16(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Value::U32(v) => Some(*v),
            _ => None,
        }
    }

    /// The value inside a variant (nested variants unwrapped); any other
    /// value is returned as is.
    pub fn unwrap_variant(&self) -> &Value {
        let mut v = self;
        while let Value::Variant(inner) = v {
            v = inner;
        }
        v
    }

    /// The items of an array (`Bytes` excluded).
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(_, items) => Some(items),
            _ => None,
        }
    }

    /// The (key, value) pairs of a dictionary; empty for anything else.
    pub fn entries(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.as_array()
            .unwrap_or(&[])
            .iter()
            .filter_map(|item| match item {
                Value::Entry(kv) => Some((&kv.0, &kv.1)),
                _ => None,
            })
    }

    /// The value of `key` in a dictionary with string or path keys.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }

    /// The strings of an `as`/`ao` array.
    pub fn strs(&self) -> impl Iterator<Item = &str> {
        self.as_array()
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::str(s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::U32(v)
    }
}

// ---------------------------------------------------------------------------
// Marshalling (always little-endian)

fn pad(buf: &mut Vec<u8>, align: usize) {
    let n = buf.len().next_multiple_of(align) - buf.len();
    buf.resize(buf.len() + n, 0);
}

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    pad(buf, 4);
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_str(buf: &mut Vec<u8>, s: &str) -> Result<()> {
    if s.as_bytes().contains(&0) {
        return Err(Error::Invalid("string contains a NUL byte"));
    }
    let len = u32::try_from(s.len()).map_err(|_| Error::Invalid("string too long"))?;
    put_u32(buf, len);
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    Ok(())
}

fn put_signature(buf: &mut Vec<u8>, s: &str) -> Result<()> {
    validate_signature(s.as_bytes()).map_err(|_| Error::Invalid("invalid signature"))?;
    buf.push(s.len() as u8);
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    Ok(())
}

/// Writes `v` as the complete type at `sig[*i]`, advancing `*i`.
fn write_value(
    buf: &mut Vec<u8>,
    sig: &[u8],
    i: &mut usize,
    v: &Value,
    depth: usize,
) -> Result<()> {
    let mismatch = Error::Invalid("value does not match its signature");
    let Some(&c) = sig.get(*i) else {
        return Err(mismatch);
    };
    *i += 1;
    macro_rules! num {
        ($align:expr, $x:expr) => {{
            pad(buf, $align);
            buf.extend_from_slice(&$x.to_le_bytes());
        }};
    }
    match (c, v) {
        (b'y', Value::Byte(x)) => buf.push(*x),
        (b'b', Value::Bool(x)) => put_u32(buf, u32::from(*x)),
        (b'n', Value::I16(x)) => num!(2, x),
        (b'q', Value::U16(x)) => num!(2, x),
        (b'i', Value::I32(x)) => num!(4, x),
        (b'u', Value::U32(x)) | (b'h', Value::UnixFd(x)) => num!(4, x),
        (b'x', Value::I64(x)) => num!(8, x),
        (b't', Value::U64(x)) => num!(8, x),
        (b'd', Value::Double(x)) => num!(8, x),
        (b's', Value::Str(s)) => put_str(buf, s)?,
        (b'o', Value::ObjectPath(s)) => {
            if !is_object_path(s) {
                return Err(Error::Invalid("invalid object path"));
            }
            put_str(buf, s)?;
        }
        (b'g', Value::Signature(s)) => put_signature(buf, s)?,
        (b'v', Value::Variant(inner)) => {
            if depth >= MAX_DEPTH {
                return Err(Error::Invalid("value nests too deep"));
            }
            let mut s = String::new();
            inner.signature(&mut s);
            validate_single(s.as_bytes()).map_err(|_| Error::Invalid("invalid variant"))?;
            put_signature(buf, &s)?;
            write_value(buf, s.as_bytes(), &mut 0, inner, depth + 1)?;
        }
        (b'a', _) => {
            if depth >= MAX_DEPTH {
                return Err(Error::Invalid("value nests too deep"));
            }
            let elem_start = *i;
            let elem_end = complete_type_end(sig, elem_start - 1, 0, 0)
                .map_err(|_| Error::Invalid("invalid signature"))?;
            let elem = &sig[elem_start..elem_end];
            put_u32(buf, 0);
            let len_at = buf.len() - 4;
            pad(buf, alignment(elem[0]));
            let start = buf.len();
            match v {
                Value::Bytes(bytes) if elem == b"y" => buf.extend_from_slice(bytes),
                Value::Array(e, items) if e.as_bytes() == elem => {
                    for item in items {
                        write_value(buf, elem, &mut 0, item, depth + 1)?;
                    }
                }
                _ => return Err(mismatch),
            }
            let len = buf.len() - start;
            if len > MAX_ARRAY {
                return Err(Error::Invalid("array too long"));
            }
            buf[len_at..len_at + 4].copy_from_slice(&(len as u32).to_le_bytes());
            *i = elem_end;
        }
        (b'(', Value::Struct(fields)) => {
            if depth >= MAX_DEPTH {
                return Err(Error::Invalid("value nests too deep"));
            }
            pad(buf, 8);
            for f in fields {
                if sig.get(*i) == Some(&b')') {
                    return Err(mismatch);
                }
                write_value(buf, sig, i, f, depth + 1)?;
            }
            if sig.get(*i) != Some(&b')') {
                return Err(mismatch);
            }
            *i += 1;
        }
        (b'{', Value::Entry(kv)) => {
            if depth >= MAX_DEPTH {
                return Err(Error::Invalid("value nests too deep"));
            }
            pad(buf, 8);
            write_value(buf, sig, i, &kv.0, depth + 1)?;
            write_value(buf, sig, i, &kv.1, depth + 1)?;
            if sig.get(*i) != Some(&b'}') {
                return Err(mismatch);
            }
            *i += 1;
        }
        _ => return Err(mismatch),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Unmarshalling

/// A bounds-checked reader over one whole message (alignment is relative to
/// the message start).
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    big_endian: bool,
}

impl<'a> Reader<'a> {
    fn align(&mut self, align: usize) -> Result<()> {
        let to = self.pos.next_multiple_of(align);
        let padding = self
            .buf
            .get(self.pos..to)
            .ok_or(Error::Malformed("truncated"))?;
        if padding.iter().any(|&b| b != 0) {
            return Err(Error::Malformed("non-zero padding"));
        }
        self.pos = to;
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(Error::Malformed("truncated"))?;
        let s = self
            .buf
            .get(self.pos..end)
            .ok_or(Error::Malformed("truncated"))?;
        self.pos = end;
        Ok(s)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.align(N)?;
        let mut b = [0u8; N];
        b.copy_from_slice(self.take(N)?);
        if self.big_endian {
            b.reverse();
        }
        Ok(b)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        self.fixed::<4>().map(u32::from_le_bytes)
    }

    /// A string body of `len` bytes plus its NUL.
    fn text(&mut self, len: usize) -> Result<&'a str> {
        let bytes = self.take(len)?;
        if self.u8()? != 0 {
            return Err(Error::Malformed("string not NUL-terminated"));
        }
        if bytes.contains(&0) {
            return Err(Error::Malformed("NUL byte in a string"));
        }
        std::str::from_utf8(bytes).map_err(|_| Error::Malformed("string is not UTF-8"))
    }

    fn string(&mut self) -> Result<&'a str> {
        let len = self.u32()? as usize;
        self.text(len)
    }

    fn signature(&mut self) -> Result<&'a str> {
        let len = self.u8()? as usize;
        let s = self.text(len)?;
        validate_signature(s.as_bytes())?;
        Ok(s)
    }

    /// Reads the complete type at `sig[*i]` (a validated signature),
    /// advancing `*i`.
    fn value(&mut self, sig: &[u8], i: &mut usize, depth: usize) -> Result<Value> {
        let c = *sig.get(*i).ok_or(Error::Malformed("invalid signature"))?;
        *i += 1;
        if matches!(c, b'a' | b'(' | b'{' | b'v') && depth >= MAX_DEPTH {
            return Err(Error::Malformed("containers nest too deep"));
        }
        Ok(match c {
            b'y' => Value::Byte(self.u8()?),
            b'b' => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Error::Malformed("boolean is not 0 or 1")),
            },
            b'n' => Value::I16(i16::from_le_bytes(self.fixed()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.fixed()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.fixed()?)),
            b'u' => Value::U32(self.u32()?),
            b'h' => Value::UnixFd(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.fixed()?)),
            b't' => Value::U64(u64::from_le_bytes(self.fixed()?)),
            b'd' => Value::Double(f64::from_le_bytes(self.fixed()?)),
            b's' => Value::Str(self.string()?.to_owned()),
            b'o' => {
                let s = self.string()?;
                if !is_object_path(s) {
                    return Err(Error::Malformed("invalid object path"));
                }
                Value::ObjectPath(s.to_owned())
            }
            b'g' => Value::Signature(self.signature()?.to_owned()),
            b'v' => {
                let s = self.signature()?;
                validate_single(s.as_bytes())?;
                Value::variant(self.value(s.as_bytes(), &mut 0, depth + 1)?)
            }
            b'a' => {
                let len = self.u32()? as usize;
                if len > MAX_ARRAY {
                    return Err(Error::Malformed("array too long"));
                }
                let elem_start = *i;
                let elem_end = complete_type_end(sig, elem_start - 1, 0, 0)?;
                let elem = &sig[elem_start..elem_end];
                self.align(alignment(elem[0]))?;
                let end = self
                    .pos
                    .checked_add(len)
                    .filter(|&e| e <= self.buf.len())
                    .ok_or(Error::Malformed("truncated"))?;
                *i = elem_end;
                if elem == b"y" {
                    return Ok(Value::Bytes(self.take(len)?.to_vec()));
                }
                let mut items = Vec::new();
                while self.pos < end {
                    items.push(self.value(elem, &mut 0, depth + 1)?);
                    if self.pos > end {
                        return Err(Error::Malformed("array element crosses the array end"));
                    }
                }
                Value::Array(
                    std::str::from_utf8(elem)
                        .map_err(|_| Error::Malformed("invalid signature"))?
                        .into(),
                    items,
                )
            }
            b'(' => {
                self.align(8)?;
                let mut fields = Vec::new();
                while sig.get(*i).is_some_and(|&c| c != b')') {
                    fields.push(self.value(sig, i, depth + 1)?);
                }
                if sig.get(*i) != Some(&b')') {
                    return Err(Error::Malformed("invalid signature"));
                }
                *i += 1;
                Value::Struct(fields)
            }
            b'{' => {
                self.align(8)?;
                let k = self.value(sig, i, depth + 1)?;
                let v = self.value(sig, i, depth + 1)?;
                if sig.get(*i) != Some(&b'}') {
                    return Err(Error::Malformed("invalid signature"));
                }
                *i += 1;
                Value::Entry(Box::new((k, v)))
            }
            _ => return Err(Error::Malformed("invalid signature")),
        })
    }
}

// ---------------------------------------------------------------------------
// Messages

/// Message type (header byte 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageType {
    MethodCall = 1,
    MethodReturn = 2,
    Error = 3,
    Signal = 4,
}

/// Header field codes.
const FIELD_PATH: u8 = 1;
const FIELD_INTERFACE: u8 = 2;
const FIELD_MEMBER: u8 = 3;
const FIELD_ERROR_NAME: u8 = 4;
const FIELD_REPLY_SERIAL: u8 = 5;
const FIELD_DESTINATION: u8 = 6;
const FIELD_SENDER: u8 = 7;
const FIELD_SIGNATURE: u8 = 8;
const FIELD_UNIX_FDS: u8 = 9;

/// Size of the fixed header part, up to the header field array's length.
pub const FIXED_HEADER: usize = 16;

/// A D-Bus message.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub kind: MessageType,
    pub flags: u8,
    /// Set by [`Connection::send`]; the sender's serial when received.
    pub serial: u32,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub reply_serial: Option<u32>,
    pub destination: Option<String>,
    pub sender: Option<String>,
    pub body: Vec<Value>,
}

impl Message {
    fn new(kind: MessageType) -> Self {
        Self {
            kind,
            flags: 0,
            serial: 0,
            path: None,
            interface: None,
            member: None,
            error_name: None,
            reply_serial: None,
            destination: None,
            sender: None,
            body: Vec::new(),
        }
    }

    /// A method call.
    pub fn method_call(destination: &str, path: &str, interface: &str, member: &str) -> Self {
        Self {
            path: Some(path.to_owned()),
            interface: Some(interface.to_owned()),
            member: Some(member.to_owned()),
            destination: Some(destination.to_owned()),
            ..Self::new(MessageType::MethodCall)
        }
    }

    /// A signal.
    #[cfg(test)]
    pub fn signal(path: &str, interface: &str, member: &str) -> Self {
        Self {
            path: Some(path.to_owned()),
            interface: Some(interface.to_owned()),
            member: Some(member.to_owned()),
            ..Self::new(MessageType::Signal)
        }
    }

    /// The (empty) reply to `call`.
    pub fn method_return(call: &Message) -> Self {
        Self {
            reply_serial: Some(call.serial),
            destination: call.sender.clone(),
            ..Self::new(MessageType::MethodReturn)
        }
    }

    /// An error reply to `call`.
    pub fn error(call: &Message, name: &str, text: &str) -> Self {
        Self {
            reply_serial: Some(call.serial),
            destination: call.sender.clone(),
            error_name: Some(name.to_owned()),
            body: if text.is_empty() {
                Vec::new()
            } else {
                vec![Value::str(text)]
            },
            ..Self::new(MessageType::Error)
        }
    }

    /// `org.freedesktop.DBus.AddMatch(rule)`.
    pub fn add_match(rule: &str) -> Self {
        Self::method_call(BUS_NAME, BUS_PATH, BUS_INTERFACE, "AddMatch")
            .with_body(vec![Value::str(rule)])
    }

    /// Sets the body.
    pub fn with_body(mut self, body: Vec<Value>) -> Self {
        self.body = body;
        self
    }

    /// Sets `NO_REPLY_EXPECTED`.
    pub fn no_reply(mut self) -> Self {
        self.flags |= FLAG_NO_REPLY_EXPECTED;
        self
    }

    /// Whether the sender expects a reply (method calls only).
    pub fn expects_reply(&self) -> bool {
        self.kind == MessageType::MethodCall && self.flags & FLAG_NO_REPLY_EXPECTED == 0
    }

    /// The body's signature.
    pub fn signature(&self) -> String {
        let mut s = String::new();
        for v in &self.body {
            v.signature(&mut s);
        }
        s
    }

    /// Argument `n` of the body.
    pub fn arg(&self, n: usize) -> Option<&Value> {
        self.body.get(n)
    }

    /// Whether this is `interface.member`.
    pub fn is(&self, interface: &str, member: &str) -> bool {
        self.interface.as_deref() == Some(interface) && self.member.as_deref() == Some(member)
    }

    /// An error reply as an [`Error::Remote`].
    pub fn to_error(&self) -> Option<Error> {
        (self.kind == MessageType::Error).then(|| Error::Remote {
            name: self.error_name.clone().unwrap_or_default(),
            message: self.arg(0).and_then(Value::as_str).unwrap_or("").to_owned(),
        })
    }

    /// The wire form of this message with `serial`, little-endian.
    pub fn marshal(&self, serial: u32) -> Result<Vec<u8>> {
        if serial == 0 {
            return Err(Error::Invalid("serial 0"));
        }
        let signature = self.signature();
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(&[b'l', self.kind as u8, self.flags, 1, 0, 0, 0, 0]);
        buf.extend_from_slice(&serial.to_le_bytes());
        buf.extend_from_slice(&[0; 4]);
        let field = |buf: &mut Vec<u8>, code: u8, v: Value| -> Result<()> {
            pad(buf, 8);
            buf.push(code);
            write_value(buf, b"v", &mut 0, &Value::variant(v), 0)
        };
        let s = |o: &Option<String>| o.clone().map(Value::Str);
        let fields = [
            (FIELD_PATH, self.path.clone().map(Value::ObjectPath)),
            (FIELD_INTERFACE, s(&self.interface)),
            (FIELD_MEMBER, s(&self.member)),
            (FIELD_ERROR_NAME, s(&self.error_name)),
            (FIELD_REPLY_SERIAL, self.reply_serial.map(Value::U32)),
            (FIELD_DESTINATION, s(&self.destination)),
            (FIELD_SENDER, s(&self.sender)),
            (
                FIELD_SIGNATURE,
                (!signature.is_empty()).then(|| Value::Signature(signature.clone())),
            ),
        ];
        for (code, v) in fields {
            if let Some(v) = v {
                field(&mut buf, code, v)?;
            }
        }
        let fields_len = (buf.len() - FIXED_HEADER) as u32;
        buf[12..16].copy_from_slice(&fields_len.to_le_bytes());
        pad(&mut buf, 8);
        let body_start = buf.len();
        let sig = signature.as_bytes();
        let mut i = 0;
        for v in &self.body {
            write_value(&mut buf, sig, &mut i, v, 0)?;
        }
        let body_len = (buf.len() - body_start) as u32;
        buf[4..8].copy_from_slice(&body_len.to_le_bytes());
        if buf.len() > MAX_MESSAGE {
            return Err(Error::Invalid("message too large"));
        }
        Ok(buf)
    }

    /// The total length of the message whose first [`FIXED_HEADER`] bytes
    /// are `head`. Fails when the frame cannot be a message (the stream
    /// cannot be resynchronized).
    pub fn frame_length(head: &[u8]) -> Result<usize> {
        if head.len() < FIXED_HEADER {
            return Err(Error::Malformed("truncated"));
        }
        let big_endian = match head[0] {
            b'l' => false,
            b'B' => true,
            _ => return Err(Error::Malformed("invalid byte order")),
        };
        if head[3] != 1 {
            return Err(Error::Malformed("unsupported protocol version"));
        }
        let word = |at: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&head[at..at + 4]);
            if big_endian {
                u32::from_be_bytes(b)
            } else {
                u32::from_le_bytes(b)
            }
        };
        let fields = u64::from(word(12)).next_multiple_of(8);
        let total = FIXED_HEADER as u64 + fields + u64::from(word(4));
        usize::try_from(total).map_err(|_| Error::Malformed("message too large"))
    }

    /// Parses exactly one message.
    pub fn unmarshal(buf: &[u8]) -> Result<Message> {
        let total = Self::frame_length(buf)?;
        if total != buf.len() {
            return Err(Error::Malformed("length mismatch"));
        }
        if total > MAX_MESSAGE {
            return Err(Error::Malformed("message too large"));
        }
        let kind = match buf[1] {
            1 => MessageType::MethodCall,
            2 => MessageType::MethodReturn,
            3 => MessageType::Error,
            4 => MessageType::Signal,
            _ => return Err(Error::Malformed("unknown message type")),
        };
        let mut r = Reader {
            buf,
            pos: 4,
            big_endian: buf[0] == b'B',
        };
        let body_len = r.u32()? as usize;
        let serial = r.u32()?;
        if serial == 0 {
            return Err(Error::Malformed("serial 0"));
        }
        let mut m = Message {
            serial,
            flags: buf[2],
            ..Message::new(kind)
        };
        let fields = r.value(b"a(yv)", &mut 0, 0)?;
        let mut seen = 0u16;
        let mut signature = String::new();
        for f in fields.as_array().unwrap_or(&[]) {
            let Value::Struct(f) = f else {
                return Err(Error::Malformed("invalid header field"));
            };
            let (Some(Value::Byte(code)), Some(Value::Variant(v))) = (f.first(), f.get(1)) else {
                return Err(Error::Malformed("invalid header field"));
            };
            if *code == 0 {
                return Err(Error::Malformed("invalid header field"));
            }
            if (1..=9).contains(code) {
                if seen & (1 << code) != 0 {
                    return Err(Error::Malformed("duplicate header field"));
                }
                seen |= 1 << code;
            }
            let text = || match &**v {
                Value::Str(s) => Ok(Some(s.clone())),
                _ => Err(Error::Malformed("header field of the wrong type")),
            };
            match *code {
                FIELD_PATH => match &**v {
                    Value::ObjectPath(p) => m.path = Some(p.clone()),
                    _ => return Err(Error::Malformed("header field of the wrong type")),
                },
                FIELD_INTERFACE => m.interface = text()?,
                FIELD_MEMBER => m.member = text()?,
                FIELD_ERROR_NAME => m.error_name = text()?,
                FIELD_DESTINATION => m.destination = text()?,
                FIELD_SENDER => m.sender = text()?,
                FIELD_REPLY_SERIAL => match &**v {
                    Value::U32(s) if *s != 0 => m.reply_serial = Some(*s),
                    _ => return Err(Error::Malformed("header field of the wrong type")),
                },
                FIELD_SIGNATURE => match &**v {
                    Value::Signature(s) => signature = s.clone(),
                    _ => return Err(Error::Malformed("header field of the wrong type")),
                },
                FIELD_UNIX_FDS => match &**v {
                    Value::U32(0) => {}
                    Value::U32(_) => {
                        return Err(Error::Malformed("file descriptors not negotiated"));
                    }
                    _ => return Err(Error::Malformed("header field of the wrong type")),
                },
                _ => {} // unknown fields are ignored (specification)
            }
        }
        r.align(8)?;
        if r.pos + body_len != total {
            return Err(Error::Malformed("length mismatch"));
        }
        let sig = signature.as_bytes();
        let mut i = 0;
        while i < sig.len() {
            m.body.push(r.value(sig, &mut i, 0)?);
        }
        if r.pos != total {
            return Err(Error::Malformed("body length does not match its signature"));
        }
        let required = match kind {
            MessageType::MethodCall => m.path.is_some() && m.member.is_some(),
            MessageType::Signal => m.path.is_some() && m.interface.is_some() && m.member.is_some(),
            MessageType::Error => m.error_name.is_some() && m.reply_serial.is_some(),
            MessageType::MethodReturn => m.reply_serial.is_some(),
        };
        if !required {
            return Err(Error::Malformed("missing header field"));
        }
        Ok(m)
    }
}

/// Answers the standard calls every object supports: `Peer.Ping`,
/// `Peer.GetMachineId` is not supported; `Introspectable.Introspect`
/// returns `introspection` when given. `None` for anything else.
pub fn standard_reply(call: &Message, introspection: Option<&str>) -> Option<Message> {
    if call.is(PEER, "Ping") {
        return Some(Message::method_return(call));
    }
    if call.is(INTROSPECTABLE, "Introspect") {
        return introspection
            .map(|xml| Message::method_return(call).with_body(vec![Value::str(xml)]));
    }
    None
}

// ---------------------------------------------------------------------------
// Bus addresses

/// The Unix socket addresses of a D-Bus address list (`unix:path=...`,
/// `unix:abstract=...`, separated by `;`), in order. Other transports are
/// skipped.
pub fn parse_address(address: &str) -> Vec<SocketAddress> {
    let mut out = Vec::new();
    for entry in address.split(';') {
        let Some(params) = entry.strip_prefix("unix:") else {
            continue;
        };
        for kv in params.split(',') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            let Some(v) = unescape(v) else {
                continue;
            };
            match k {
                "path" => out.push(SocketAddress::Path(v)),
                "abstract" => out.push(SocketAddress::Abstract(v)),
                _ => {}
            }
        }
    }
    out
}

/// A Unix socket address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketAddress {
    Path(Vec<u8>),
    Abstract(Vec<u8>),
}

/// `%xx` unescaping of an address value.
fn unescape(v: &str) -> Option<Vec<u8>> {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

fn connect(addr: &SocketAddress) -> io::Result<UnixStream> {
    use std::os::unix::ffi::OsStrExt;
    match addr {
        SocketAddress::Path(p) => UnixStream::connect(std::ffi::OsStr::from_bytes(p)),
        #[cfg(any(target_os = "linux", target_os = "android"))]
        SocketAddress::Abstract(name) => {
            #[cfg(target_os = "android")]
            use std::os::android::net::SocketAddrExt;
            #[cfg(target_os = "linux")]
            use std::os::linux::net::SocketAddrExt;
            let a = std::os::unix::net::SocketAddr::from_abstract_name(name)?;
            UnixStream::connect_addr(&a)
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        SocketAddress::Abstract(_) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "abstract sockets are Linux-only",
        )),
    }
}

// ---------------------------------------------------------------------------
// Connection

/// A connection to a message bus. See the module documentation.
pub struct Connection {
    stream: UnixStream,
    unique_name: String,
    serial: u32,
    /// Received bytes not parsed yet, from `rpos`.
    rbuf: Vec<u8>,
    rpos: usize,
    /// Bytes of an oversized message still to drop.
    discard: usize,
    /// Messages read during a blocking [`call`](Self::call).
    queue: VecDeque<Message>,
}

impl Connection {
    /// Connects to the system bus: `DBUS_SYSTEM_BUS_ADDRESS`, else
    /// [`SYSTEM_BUS_SOCKET`].
    pub fn system() -> Result<Self> {
        match std::env::var(SYSTEM_BUS_ADDRESS_ENV) {
            Ok(a) if !a.is_empty() => Self::open(&a),
            _ => Self::from_stream(UnixStream::connect(SYSTEM_BUS_SOCKET)?),
        }
    }

    /// Connects to the first reachable Unix address of `address`.
    pub fn open(address: &str) -> Result<Self> {
        let mut last = Error::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no usable unix address in the D-Bus address",
        ));
        for a in parse_address(address) {
            match connect(&a) {
                Ok(stream) => return Self::from_stream(stream),
                Err(e) => last = Error::Io(e),
            }
        }
        Err(last)
    }

    /// Authenticates on a connected stream and says `Hello`.
    pub fn from_stream(mut stream: UnixStream) -> Result<Self> {
        let leftover = authenticate(&mut stream)?;
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let mut conn = Self {
            stream,
            unique_name: String::new(),
            serial: 0,
            rbuf: leftover,
            rpos: 0,
            discard: 0,
            queue: VecDeque::new(),
        };
        let reply = conn.call(
            &Message::method_call(BUS_NAME, BUS_PATH, BUS_INTERFACE, "Hello"),
            AUTH_TIMEOUT,
        )?;
        conn.unique_name = reply
            .arg(0)
            .and_then(Value::as_str)
            .ok_or(Error::Malformed("Hello reply without a name"))?
            .to_owned();
        Ok(conn)
    }

    /// The unique name the bus gave this connection (`:1.42`).
    #[cfg(test)]
    pub fn unique_name(&self) -> &str {
        &self.unique_name
    }

    /// Sends `msg` with the next serial, which is returned.
    pub fn send(&mut self, msg: &Message) -> Result<u32> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let serial = self.serial;
        let bytes = msg.marshal(serial)?;
        self.stream.write_all(&bytes)?;
        Ok(serial)
    }

    /// Whether messages are already waiting (read during a blocking call):
    /// call [`read`](Self::read) before sleeping on the socket.
    pub fn has_queued(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Appends to `out` the messages queued and those the socket has now,
    /// without blocking. On end of stream, the messages read are in `out`
    /// and [`Error::Closed`] is returned.
    pub fn read(&mut self, out: &mut Vec<Message>) -> Result<()> {
        out.extend(self.queue.drain(..));
        self.drain_socket(out)
    }

    /// Reads and parses until the socket has nothing more.
    fn drain_socket(&mut self, out: &mut Vec<Message>) -> Result<()> {
        loop {
            let more = self.fill_once();
            self.extract(out)?;
            if !more? {
                return Ok(());
            }
        }
    }

    /// One non-blocking `recv` of up to [`READ_CHUNK`] bytes: `false` when
    /// the socket has nothing more. Reading chunk by chunk, each followed by
    /// [`extract`](Self::extract), bounds the buffer to one message (an
    /// oversized one is dropped as it comes).
    fn fill_once(&mut self) -> Result<bool> {
        let len = self.rbuf.len();
        self.rbuf.resize(len + READ_CHUNK, 0);
        loop {
            // at most READ_CHUNK bytes into the buffer's tail
            let n = match rustix::net::recv(
                &self.stream,
                &mut self.rbuf[len..],
                rustix::net::RecvFlags::DONTWAIT,
            ) {
                Ok((n, _)) => n,
                Err(e) => {
                    let e = io::Error::from(e);
                    if e.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    self.rbuf.truncate(len);
                    return match e.kind() {
                        io::ErrorKind::WouldBlock => Ok(false),
                        _ => Err(Error::Io(e)),
                    };
                }
            };
            self.rbuf.truncate(len + n);
            return if n == 0 { Err(Error::Closed) } else { Ok(true) };
        }
    }

    /// Parses the complete messages buffered.
    fn extract(&mut self, out: &mut Vec<Message>) -> Result<()> {
        loop {
            if self.discard > 0 {
                let d = self.discard.min(self.rbuf.len() - self.rpos);
                self.rpos += d;
                self.discard -= d;
                if self.discard > 0 {
                    break;
                }
            }
            let avail = &self.rbuf[self.rpos..];
            if avail.len() < FIXED_HEADER {
                break;
            }
            let total = Message::frame_length(avail)?;
            if total > MAX_MESSAGE {
                log::warn!("D-Bus: dropped a message of {total} bytes (limit {MAX_MESSAGE})");
                self.discard = total;
                continue;
            }
            if avail.len() < total {
                // make room once for the whole message
                self.rbuf.reserve(total - avail.len());
                break;
            }
            match Message::unmarshal(&avail[..total]) {
                Ok(m) => out.push(m),
                Err(e) => log::warn!("D-Bus: dropped a message: {e}"),
            }
            self.rpos += total;
        }
        if self.rpos > 0 {
            self.rbuf.drain(..self.rpos);
            self.rpos = 0;
        }
        if self.rbuf.capacity() > 4 * READ_CHUNK && self.rbuf.len() < READ_CHUNK {
            self.rbuf.shrink_to(READ_CHUNK);
        }
        Ok(())
    }

    /// Sends a method call and waits up to `timeout` for its reply;
    /// other messages read meanwhile are queued for [`read`](Self::read).
    /// An error reply is returned as [`Error::Remote`]. Blocks: for the
    /// connection setup and tests, not for menus.
    pub fn call(&mut self, msg: &Message, timeout: Duration) -> Result<Message> {
        let serial = self.send(msg)?;
        let deadline = Instant::now() + timeout;
        let mut got = Vec::new();
        loop {
            let r = self.drain_socket(&mut got);
            let mut reply = None;
            for m in got.drain(..) {
                if reply.is_none()
                    && matches!(m.kind, MessageType::MethodReturn | MessageType::Error)
                    && m.reply_serial == Some(serial)
                {
                    reply = Some(m);
                } else {
                    self.queue.push_back(m);
                }
            }
            if let Some(m) = reply {
                return match m.to_error() {
                    Some(e) => Err(e),
                    None => Ok(m),
                };
            }
            r?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            if let Err(e) = crate::core::sys::poll_in(&self.stream, ms)
                && e.kind() != io::ErrorKind::Interrupted
            {
                return Err(Error::Io(e));
            }
        }
    }
}

impl AsFd for Connection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// The `AUTH EXTERNAL` handshake; returns the bytes read past the `OK`
/// line.
fn authenticate(stream: &mut UnixStream) -> Result<Vec<u8>> {
    stream.set_read_timeout(Some(AUTH_TIMEOUT))?;
    stream.set_write_timeout(Some(AUTH_TIMEOUT))?;
    let uid = rustix::process::geteuid().as_raw();
    let hex: String = uid
        .to_string()
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    stream.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
    let mut buf = Vec::with_capacity(128);
    let line_end = loop {
        if let Some(p) = buf.windows(2).position(|w| w == b"\r\n") {
            break p;
        }
        if buf.len() > MAX_AUTH_LINE {
            return Err(Error::Auth("reply line too long".into()));
        }
        let mut chunk = [0u8; 128];
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(Error::Closed);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let line = String::from_utf8_lossy(&buf[..line_end]).into_owned();
    if line != "OK" && !line.starts_with("OK ") {
        // REJECTED <mechanisms>, ERROR...
        let _ = stream.write_all(b"CANCEL\r\n");
        return Err(Error::Auth(line));
    }
    stream.write_all(b"BEGIN\r\n")?;
    Ok(buf.split_off(line_end + 2))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) fn fixture(name: &str) -> Vec<u8> {
        crate::test_support::fixture_bytes(&format!("mister-system/dbus/{name}"))
    }

    /// The fixtures written by GLib's GDBus (`Gio.DBusMessage.to_blob`), an
    /// independent marshaller.
    const FIXTURES: &[&str] = &[
        "managed-objects.bin",
        "managed-objects-be.bin",
        "interfaces-added.bin",
        "interfaces-removed.bin",
        "properties-changed.bin",
        "battery-changed.bin",
        "request-confirmation.bin",
        "error-reply.bin",
        "name-owner-changed.bin",
    ];

    fn roundtrip(m: &Message) -> Message {
        let bytes = m.marshal(7).unwrap();
        assert_eq!(Message::frame_length(&bytes).unwrap(), bytes.len());
        let back = Message::unmarshal(&bytes).unwrap();
        assert_eq!(back.serial, 7);
        back
    }

    #[test]
    fn signatures_are_validated() {
        for ok in [
            "",
            "y",
            "a{sv}",
            "a{oa{sa{sv}}}",
            "(yv)",
            "a(yv)",
            "aay",
            "a{qv}",
            "sa{sv}as",
            "h",
        ] {
            validate_signature(ok.as_bytes()).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            "a", "()", "(", ")", "{sv}", "a{vs}", "a{s}", "a{svs}", "z", "a{(s)v}", "(s", "a{sv",
        ] {
            assert!(validate_signature(bad.as_bytes()).is_err(), "{bad}");
        }
        let deep_arrays = "a".repeat(33) + "y";
        assert!(validate_signature(deep_arrays.as_bytes()).is_err());
        let ok_arrays = "a".repeat(32) + "y";
        assert!(validate_signature(ok_arrays.as_bytes()).is_ok());
        let deep_structs = "(".repeat(33) + "y" + &")".repeat(33);
        assert!(validate_signature(deep_structs.as_bytes()).is_err());
        assert!(validate_signature("y".repeat(256).as_bytes()).is_err());
        assert!(validate_single(b"s").is_ok());
        assert!(validate_single(b"ss").is_err());
        assert!(validate_single(b"").is_err());
    }

    #[test]
    fn object_paths() {
        for ok in [
            "/",
            "/org/bluez",
            "/org/bluez/hci0/dev_00_11_22_33_44_55",
            "/a_b/C9",
        ] {
            assert!(is_object_path(ok), "{ok}");
        }
        for bad in ["", "org", "/org/", "//", "/org//bluez", "/org-bluez", "/é"] {
            assert!(!is_object_path(bad), "{bad}");
        }
    }

    #[test]
    fn method_call_wire_format() {
        // the reference bytes of libdbus for Hello, serial 1
        let bytes = Message::method_call(BUS_NAME, BUS_PATH, BUS_INTERFACE, "Hello")
            .marshal(1)
            .unwrap();
        let mut expected = vec![b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0x6d, 0, 0, 0];
        let push = |e: &mut Vec<u8>, code: u8, sig: u8, s: &str| {
            while !e.len().is_multiple_of(8) {
                e.push(0);
            }
            e.extend_from_slice(&[code, 1, sig, 0]);
            e.extend_from_slice(&(s.len() as u32).to_le_bytes());
            e.extend_from_slice(s.as_bytes());
            e.push(0);
        };
        push(&mut expected, 1, b'o', BUS_PATH);
        push(&mut expected, 2, b's', BUS_INTERFACE);
        push(&mut expected, 3, b's', "Hello");
        push(&mut expected, 6, b's', BUS_NAME);
        assert_eq!(expected.len() - 16, 0x6d);
        while expected.len() % 8 != 0 {
            expected.push(0);
        }
        assert_eq!(bytes, expected);
    }

    #[test]
    fn messages_round_trip() {
        let call = Message::method_call(
            "org.bluez",
            "/org/bluez",
            "org.bluez.AgentManager1",
            "RegisterAgent",
        )
        .with_body(vec![
            Value::path("/misterstation/agent"),
            Value::str("DisplayYesNo"),
        ]);
        let back = roundtrip(&call);
        assert_eq!(back.body, call.body);
        assert_eq!(back.path.as_deref(), Some("/org/bluez"));
        assert_eq!(back.signature(), "os");
        assert!(back.expects_reply());

        let set = Message::method_call("org.bluez", "/org/bluez/hci0", PROPERTIES, "Set")
            .with_body(vec![
                Value::str("org.bluez.Adapter1"),
                Value::str("Powered"),
                Value::variant(Value::Bool(true)),
            ]);
        assert_eq!(roundtrip(&set).body, set.body);

        let mut incoming = call.clone();
        incoming.serial = 9;
        incoming.sender = Some(":1.4".into());
        let err = roundtrip(&Message::error(&incoming, "org.bluez.Error.Rejected", "no"));
        assert_eq!(err.reply_serial, Some(9));
        assert_eq!(err.destination.as_deref(), Some(":1.4"));
        assert_eq!(
            err.to_error().unwrap().to_string(),
            "org.bluez.Error.Rejected: no"
        );

        let sig =
            Message::signal("/org/bluez/hci0", PROPERTIES, "PropertiesChanged").with_body(vec![
                Value::str("org.bluez.Adapter1"),
                Value::dict_sv([
                    ("Discovering", Value::Bool(true)),
                    ("Class", Value::U32(0x7c010c)),
                ]),
                Value::Array("s".into(), vec![Value::str("RSSI")]),
            ]);
        let back = roundtrip(&sig);
        assert_eq!(back.body, sig.body);
        assert_eq!(back.signature(), "sa{sv}as");
        assert_eq!(
            back.arg(1)
                .unwrap()
                .get("Discovering")
                .unwrap()
                .unwrap_variant(),
            &Value::Bool(true)
        );
        assert_eq!(back.arg(2).unwrap().strs().collect::<Vec<_>>(), ["RSSI"]);
        assert!(!roundtrip(&sig.clone().no_reply()).expects_reply());
    }

    #[test]
    fn marshalling_rejects_values_that_do_not_fit() {
        let bad = [
            Value::Array("s".into(), vec![Value::U32(1)]),
            Value::path("not/a/path"),
            Value::str("nul\0inside"),
            Value::Struct(vec![]),
            Value::Signature("a{".into()),
        ];
        for v in bad {
            let m = Message::signal("/a", "a.b", "C").with_body(vec![v.clone()]);
            assert!(m.marshal(1).is_err(), "{v:?}");
        }
        assert!(Message::signal("/a", "a.b", "C").marshal(0).is_err());
    }

    #[test]
    fn gdbus_fixtures_parse() {
        for name in FIXTURES {
            let bytes = fixture(name);
            let m = Message::unmarshal(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            // what we write back parses to the same message
            let again = Message::unmarshal(&m.marshal(m.serial).unwrap()).unwrap();
            assert_eq!(again, m, "{name}");
        }
        let le = Message::unmarshal(&fixture("managed-objects.bin")).unwrap();
        let be = Message::unmarshal(&fixture("managed-objects-be.bin")).unwrap();
        assert_eq!(le.body, be.body);
        assert_eq!(le.signature(), "a{oa{sa{sv}}}");
        assert_eq!(le.kind, MessageType::MethodReturn);
        let hci0 = le.arg(0).unwrap().get("/org/bluez/hci0").unwrap();
        let adapter = hci0.get("org.bluez.Adapter1").unwrap();
        assert_eq!(
            adapter.get("Address").unwrap().unwrap_variant().as_str(),
            Some("00:1A:7D:DA:71:13")
        );
        let err = Message::unmarshal(&fixture("error-reply.bin")).unwrap();
        assert_eq!(
            err.to_error().unwrap().remote_name(),
            Some("org.bluez.Error.AuthenticationFailed")
        );
    }

    #[test]
    fn our_messages_are_accepted_by_the_reference_fixture_layout() {
        // the GDBus fixture of a RequestConfirmation call parses to what we
        // would build ourselves
        let m = Message::unmarshal(&fixture("request-confirmation.bin")).unwrap();
        assert_eq!(m.kind, MessageType::MethodCall);
        assert!(m.is("org.bluez.Agent1", "RequestConfirmation"));
        assert_eq!(
            m.body,
            vec![
                Value::path("/org/bluez/hci0/dev_E4_17_D8_00_00_01"),
                Value::U32(123456)
            ]
        );
    }

    #[test]
    fn unmarshal_rejects_malformed_headers() {
        let good = Message::signal("/a", "a.b", "C")
            .with_body(vec![Value::str("x")])
            .marshal(3)
            .unwrap();
        assert!(Message::unmarshal(&good).is_ok());
        let mutate = |at: usize, v: u8| {
            let mut b = good.clone();
            b[at] = v;
            Message::unmarshal(&b)
        };
        assert!(mutate(0, b'x').is_err()); // byte order
        assert!(mutate(1, 0).is_err()); // type
        assert!(mutate(1, 5).is_err());
        assert!(mutate(3, 2).is_err()); // version
        assert!(mutate(8, 0).is_err()); // serial 3 becomes 0
        assert!(Message::unmarshal(&good[..good.len() - 1]).is_err());
        let mut longer = good.clone();
        longer.push(0);
        assert!(Message::unmarshal(&longer).is_err());
        // a signal without its member
        let mut m = Message::signal("/a", "a.b", "C");
        m.member = None;
        assert!(Message::unmarshal(&m.marshal(1).unwrap()).is_err());
        // a return without reply serial
        let r = Message::new(MessageType::MethodReturn);
        assert!(Message::unmarshal(&r.marshal(1).unwrap()).is_err());
    }

    #[test]
    fn unmarshal_rejects_bad_values() {
        let body_of = |v: Value| {
            Message::signal("/a", "a.b", "C")
                .with_body(vec![v])
                .marshal(1)
                .unwrap()
        };
        // boolean 2
        let mut b = body_of(Value::Bool(true));
        let n = b.len();
        b[n - 4] = 2;
        assert!(Message::unmarshal(&b).is_err());
        // invalid UTF-8
        let mut b = body_of(Value::str("ab"));
        let n = b.len();
        b[n - 3] = 0xff;
        assert!(Message::unmarshal(&b).is_err());
        // missing NUL
        let mut b = body_of(Value::str("ab"));
        let n = b.len();
        b[n - 1] = b'c';
        assert!(Message::unmarshal(&b).is_err());
        // NUL inside
        let mut b = body_of(Value::str("ab"));
        let n = b.len();
        b[n - 3] = 0;
        assert!(Message::unmarshal(&b).is_err());
        // non-zero padding between a byte and a u32
        let mut b = body_of(Value::Struct(vec![Value::Byte(1), Value::U32(2)]));
        let n = b.len();
        b[n - 5] = 1;
        assert!(Message::unmarshal(&b).is_err());
        // file descriptors announced
        let m = raw_signal(&[FIELD_UNIX_FDS, 1, b'u', 0, 1, 0, 0, 0], &[]);
        assert!(matches!(
            Message::unmarshal(&m),
            Err(Error::Malformed("file descriptors not negotiated"))
        ));
        let m = raw_signal(&[FIELD_UNIX_FDS, 1, b'u', 0, 0, 0, 0, 0], &[]);
        assert!(Message::unmarshal(&m).is_ok());
        // a header field of the wrong type
        let m = raw_signal(&[FIELD_SENDER, 1, b'u', 0, 1, 0, 0, 0], &[]);
        assert!(Message::unmarshal(&m).is_err());
        // a signature and no body
        let m = raw_signal(&[FIELD_SIGNATURE, 1, b'g', 0, 1, b'u', 0], &[]);
        assert!(Message::unmarshal(&m).is_err());
        // unknown header fields are ignored
        let m = raw_signal(&[42, 1, b'y', 0, 1], &[]);
        assert!(Message::unmarshal(&m).is_ok());
    }

    /// A signal `/a a.b.C` with one more header field (`field`: code,
    /// variant) and a raw body.
    fn raw_signal(field: &[u8], body: &[u8]) -> Vec<u8> {
        let mut b = Message::signal("/a", "a.b", "C").marshal(1).unwrap();
        pad(&mut b, 8);
        b.extend_from_slice(field);
        let fields_len = (b.len() - FIXED_HEADER) as u32;
        b[12..16].copy_from_slice(&fields_len.to_le_bytes());
        pad(&mut b, 8);
        b.extend_from_slice(body);
        b[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
        b
    }

    #[test]
    fn nesting_is_bounded() {
        let nest = |n: usize| {
            let mut v = Value::Byte(1);
            for _ in 0..n {
                v = Value::variant(v);
            }
            Message::signal("/a", "a.b", "C").with_body(vec![v])
        };
        assert_eq!(roundtrip(&nest(MAX_DEPTH)), nest(MAX_DEPTH).tap_serial(7));
        assert!(nest(MAX_DEPTH + 1).marshal(1).is_err());
        // written by hand: MAX_DEPTH + 1 variants, then a byte
        let mut body = Vec::new();
        for _ in 0..MAX_DEPTH {
            body.extend_from_slice(&[1, b'v', 0]);
        }
        body.extend_from_slice(&[1, b'y', 0, 7]);
        let m = raw_signal(&[FIELD_SIGNATURE, 1, b'g', 0, 1, b'v', 0], &body);
        assert!(matches!(
            Message::unmarshal(&m),
            Err(Error::Malformed("containers nest too deep"))
        ));
        let m = raw_signal(&[FIELD_SIGNATURE, 1, b'g', 0, 1, b'v', 0], &body[3..]);
        assert!(Message::unmarshal(&m).is_ok());
    }

    impl Message {
        fn tap_serial(mut self, serial: u32) -> Self {
            self.serial = serial;
            self
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(
            parse_address("unix:path=/run/dbus/system_bus_socket"),
            [SocketAddress::Path(b"/run/dbus/system_bus_socket".to_vec())]
        );
        assert_eq!(
            parse_address("tcp:host=x;unix:abstract=/tmp/dbus-X%2c1,guid=00;unix:path=/a%20b"),
            [
                SocketAddress::Abstract(b"/tmp/dbus-X,1".to_vec()),
                SocketAddress::Path(b"/a b".to_vec())
            ]
        );
        assert!(parse_address("unix:path=%zz").is_empty());
        assert!(parse_address("").is_empty());
    }

    // -- fuzzing -------------------------------------------------------------

    /// xorshift64*: deterministic, no dependency.
    pub(crate) struct Rng(u64);

    impl Rng {
        pub(crate) fn new(seed: u64) -> Self {
            Self(seed.max(1))
        }
        pub(crate) fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        pub(crate) fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn mutate(rng: &mut Rng, data: &mut Vec<u8>) {
        match rng.below(6) {
            0 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] ^= 1 << rng.below(8);
            }
            1 if !data.is_empty() => {
                let i = rng.below(data.len());
                data[i] = rng.next() as u8;
            }
            2 => {
                let n = rng.below(data.len() + 1);
                data.truncate(n);
            }
            3 => {
                let i = rng.below(data.len() + 1);
                data.insert(i, rng.next() as u8);
            }
            4 if data.len() >= 4 => {
                // a length or count word set to an interesting value
                let i = rng.below(data.len() - 3) & !3;
                let v: u32 = [0, 1, 0xff, 0x7fff_ffff, 0xffff_ffff, 1 << 26][rng.below(6)];
                data[i..i + 4].copy_from_slice(&v.to_le_bytes());
            }
            _ if !data.is_empty() => {
                let i = rng.below(data.len());
                data.remove(i);
            }
            _ => data.push(rng.next() as u8),
        }
    }

    /// Feeds the frame logic and the parser the way the connection does.
    fn parse_like_connection(data: &[u8]) {
        if let Ok(total) = Message::frame_length(data)
            && total <= MAX_MESSAGE
            && total <= data.len()
            && let Ok(m) = Message::unmarshal(&data[..total])
        {
            // a message that parsed must write back and parse the same
            // (compared as bytes: a NaN is not equal to itself)
            let bytes = m.marshal(m.serial).unwrap();
            let again = Message::unmarshal(&bytes).unwrap();
            assert_eq!(again.marshal(again.serial).unwrap(), bytes);
        }
        let _ = Message::unmarshal(data);
    }

    /// Fuzz iterations: 4000 by default (well under a second), more with
    /// `MISTERSTATION_FUZZ_ITERATIONS` (5 million ran clean).
    pub(crate) fn fuzz_iterations() -> usize {
        std::env::var("MISTERSTATION_FUZZ_ITERATIONS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4000)
    }

    #[test]
    fn fuzz_mutated_messages_never_panic() {
        let mut seeds: Vec<Vec<u8>> = FIXTURES.iter().map(|n| fixture(n)).collect();
        seeds.push(
            Message::signal("/a", "a.b", "C")
                .with_body(vec![Value::Struct(vec![
                    Value::I16(-2),
                    Value::U64(9),
                    Value::Double(0.5),
                    Value::Signature("a{sv}".into()),
                    Value::UnixFd(0),
                    Value::Array("ay".into(), vec![Value::Bytes(vec![1, 2])]),
                ])])
                .marshal(1)
                .unwrap(),
        );
        let mut rng = Rng::new(0x5EED_D8B5);
        for i in 0..fuzz_iterations() {
            let mut data = seeds[i % seeds.len()].clone();
            for _ in 0..1 + rng.below(4) {
                mutate(&mut rng, &mut data);
            }
            parse_like_connection(&data);
        }
    }

    #[test]
    fn fuzz_random_bytes_never_panic() {
        let mut rng = Rng::new(42);
        for _ in 0..fuzz_iterations() {
            let len = rng.below(96);
            let mut data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            // give most inputs a plausible fixed header so the parser goes deeper
            if data.len() >= 16 && rng.below(4) != 0 {
                data[0] = b'l';
                data[1] = 1 + rng.below(4) as u8;
                data[3] = 1;
                let fields = (rng.below(len.saturating_sub(16) + 1)) as u32;
                data[12..16].copy_from_slice(&fields.to_le_bytes());
                let body = (len as u32).saturating_sub(16 + fields.next_multiple_of(8));
                data[4..8].copy_from_slice(&body.to_le_bytes());
            }
            parse_like_connection(&data);
        }
    }

    /// A random value of a random type, at most `depth` containers deep.
    pub(crate) fn random_value(rng: &mut Rng, depth: usize) -> Value {
        let leaf = depth == 0;
        let string = |rng: &mut Rng| -> String {
            let alphabet = ["a", "Z", "0", " ", "é", "/", "_", "\u{1F3AE}"];
            (0..rng.below(6))
                .map(|_| alphabet[rng.below(alphabet.len())])
                .collect()
        };
        match rng.below(if leaf { 13 } else { 18 }) {
            0 => Value::Byte(rng.next() as u8),
            1 => Value::Bool(rng.below(2) == 1),
            2 => Value::I16(rng.next() as i16),
            3 => Value::U16(rng.next() as u16),
            4 => Value::I32(rng.next() as i32),
            5 => Value::U32(rng.next() as u32),
            6 => Value::I64(rng.next() as i64),
            7 => Value::U64(rng.next()),
            8 => Value::Double((rng.next() as i32) as f64 / 8.0),
            9 => Value::Str(string(rng)),
            10 => Value::ObjectPath(["/", "/org/bluez", "/a/b_1"][rng.below(3)].into()),
            11 => Value::Signature(["", "s", "a{sv}", "(yv)"][rng.below(4)].into()),
            12 => Value::Bytes((0..rng.below(5)).map(|_| rng.next() as u8).collect()),
            13 => Value::variant(random_value(rng, depth - 1)),
            14 | 15 => {
                // homogeneous array: items of the first item's type
                let first = random_value(rng, depth - 1);
                let mut sig = String::new();
                first.signature(&mut sig);
                let mut items = vec![first];
                for _ in 0..rng.below(3) {
                    let v = random_value(rng, depth - 1);
                    let mut s = String::new();
                    v.signature(&mut s);
                    if s == sig {
                        items.push(v);
                    }
                }
                if rng.below(4) == 0 {
                    items.clear();
                }
                if sig == "y" {
                    // `ay` always reads back as bytes
                    return Value::Bytes(items.iter().filter_map(Value::as_u8).collect());
                }
                Value::Array(sig.into(), items)
            }
            16 => {
                let key = Value::Str(string(rng));
                let n = rng.below(3);
                let items = (0..n)
                    .map(|_| {
                        Value::Entry(Box::new((
                            key.clone(),
                            Value::variant(random_value(rng, depth - 1)),
                        )))
                    })
                    .collect();
                Value::Array("{sv}".into(), items)
            }
            _ => Value::Struct(
                (0..1 + rng.below(3))
                    .map(|_| random_value(rng, depth - 1))
                    .collect(),
            ),
        }
    }

    #[test]
    fn property_random_values_round_trip() {
        let mut rng = Rng::new(7);
        for _ in 0..2000 {
            let body: Vec<Value> = (0..rng.below(4))
                .map(|_| random_value(&mut rng, 4))
                .collect();
            let m = Message::signal("/org/bluez", "org.bluez.Test", "T").with_body(body);
            if m.signature().len() > MAX_SIGNATURE {
                continue;
            }
            let back = roundtrip(&m);
            assert_eq!(back.body, m.body);
        }
    }

    // -- connections -----------------------------------------------------------

    /// The bus side of a socket pair: answers the handshake and `Hello`.
    pub(crate) fn fake_bus_handshake(bus: &mut UnixStream, name: &str) {
        let mut buf = [0u8; 256];
        let mut got = Vec::new();
        while !got.windows(2).any(|w| w == b"\r\n") {
            let n = bus.read(&mut buf).unwrap();
            assert!(n > 0);
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got[0], 0);
        assert!(got.starts_with(b"\0AUTH EXTERNAL "));
        bus.write_all(b"OK 1234deadbeef\r\n").unwrap();
        let mut got = Vec::new();
        while !got.ends_with(b"BEGIN\r\n") {
            let n = bus.read(&mut buf[..1]).unwrap();
            assert!(n > 0);
            got.extend_from_slice(&buf[..n]);
        }
        let hello = read_message(bus);
        assert!(hello.is(BUS_INTERFACE, "Hello"));
        let mut reply = Message::method_return(&hello).with_body(vec![Value::str(name)]);
        reply.sender = Some(BUS_NAME.into());
        reply.destination = Some(name.into());
        bus.write_all(&reply.marshal(1).unwrap()).unwrap();
    }

    /// Reads one whole message from a blocking stream.
    pub(crate) fn read_message(s: &mut UnixStream) -> Message {
        let mut head = [0u8; FIXED_HEADER];
        s.read_exact(&mut head).unwrap();
        let total = Message::frame_length(&head).unwrap();
        let mut all = head.to_vec();
        all.resize(total, 0);
        s.read_exact(&mut all[FIXED_HEADER..]).unwrap();
        Message::unmarshal(&all).unwrap()
    }

    #[test]
    fn connection_over_a_socket_pair() {
        let (client, mut bus) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            fake_bus_handshake(&mut bus, ":1.7");
            // a signal before the reply is queued, the reply is returned
            let call = read_message(&mut bus);
            assert!(call.is("org.test", "Echo"));
            let sig = Message::signal("/x", "org.test", "Tick");
            bus.write_all(&sig.marshal(1).unwrap()).unwrap();
            let reply = Message::method_return(&call).with_body(call.body.clone());
            bus.write_all(&reply.marshal(2).unwrap()).unwrap();
            // an oversized message is skipped, then a good one is delivered
            let mut big = vec![b'l', 4, 0, 1];
            big.extend_from_slice(&(MAX_MESSAGE as u32).to_le_bytes());
            big.extend_from_slice(&[3, 0, 0, 0, 0, 0, 0, 0]);
            big.resize(16 + MAX_MESSAGE, 0);
            bus.write_all(&big).unwrap();
            bus.write_all(
                &Message::signal("/y", "org.test", "After")
                    .marshal(4)
                    .unwrap(),
            )
            .unwrap();
            // a malformed message with a good frame is dropped
            let mut bad = Message::signal("/z", "org.test", "Bad").marshal(5).unwrap();
            bad[1] = 9;
            bus.write_all(&bad).unwrap();
            bus.write_all(
                &Message::signal("/z", "org.test", "Last")
                    .marshal(6)
                    .unwrap(),
            )
            .unwrap();
            bus
        });
        let mut conn = Connection::from_stream(client).unwrap();
        assert_eq!(conn.unique_name(), ":1.7");
        let reply = conn
            .call(
                &Message::method_call("org.test", "/", "org.test", "Echo")
                    .with_body(vec![Value::U32(5)]),
                crate::test_support::WAIT,
            )
            .unwrap();
        assert_eq!(reply.body, [Value::U32(5)]);
        assert!(conn.has_queued());
        let mut got = Vec::new();
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                conn.read(&mut got).unwrap();
                got.len() >= 3
            }),
            "fewer than 3 messages"
        );
        let members: Vec<_> = got.iter().map(|m| m.member.clone().unwrap()).collect();
        assert_eq!(members, ["Tick", "After", "Last"]);
        assert!(conn.rbuf.capacity() <= 4 * READ_CHUNK);
        let bus = t.join().unwrap();
        drop(bus);
        let mut rest = Vec::new();
        // a child forked by another test may hold the bus end until its
        // exec: wait for a deadline, not a number of reads
        let closed = crate::test_support::wait_until(crate::test_support::WAIT, || {
            matches!(conn.read(&mut rest), Err(Error::Closed))
        });
        assert!(closed);
    }

    #[test]
    fn rejected_authentication_and_timeouts() {
        let (client, mut bus) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            let _ = bus.read(&mut buf).unwrap();
            bus.write_all(b"REJECTED DBUS_COOKIE_SHA1\r\n").unwrap();
            bus
        });
        assert!(
            matches!(Connection::from_stream(client), Err(Error::Auth(s)) if s.starts_with("REJECTED"))
        );
        drop(t.join());

        let (client, mut bus) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            fake_bus_handshake(&mut bus, ":1.8");
            let _ = read_message(&mut bus); // never answered
            bus
        });
        let mut conn = Connection::from_stream(client).unwrap();
        let r = conn.call(
            &Message::method_call("org.test", "/", "org.test", "Slow"),
            Duration::from_millis(20),
        );
        assert!(matches!(r, Err(Error::Timeout)));
        drop(t.join());
    }

    /// A private `dbus-daemon` (Debian package `dbus-daemon`), when
    /// installed: the real bus checks every message we send and routes
    /// signals by our match rules.
    pub(crate) struct PrivateBus {
        child: std::process::Child,
        pub(crate) address: String,
        _dir: tempfile::TempDir,
    }

    impl PrivateBus {
        fn start() -> Option<Self> {
            let daemon = ["/usr/bin/dbus-daemon", "/bin/dbus-daemon"]
                .into_iter()
                .map(PathBuf::from)
                .find(|p| p.exists())?;
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("bus");
            let config = dir.path().join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                     \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
                     <busconfig><type>session</type><listen>unix:path={}</listen>\
                     <auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/>\
                     <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n",
                    socket.display()
                ),
            )
            .unwrap();
            let mut child = std::process::Command::new(&daemon)
                .arg(format!("--config-file={}", config.display()))
                .arg("--nofork")
                .arg("--nopidfile")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap_or_else(|e| panic!("{}: {e}", daemon.display()));
            // A deadline, not a count of polls: under load the daemon can
            // take seconds. An installed daemon that never listens is a
            // failure, not a skip, and is not left running.
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while !socket.exists() {
                if std::time::Instant::now() > deadline || !matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("dbus-daemon did not open {}", socket.display());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Some(Self {
                child,
                address: format!("unix:path={}", socket.display()),
                _dir: dir,
            })
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// A private bus, or `None` (a visible skip, a failure when
    /// `MISTERSTATION_TESTS_REQUIRE` lists `dbus`) when `dbus-daemon` is
    /// missing.
    pub(crate) fn private_bus() -> Option<PrivateBus> {
        let bus = PrivateBus::start();
        if bus.is_none() {
            crate::test_support::skip(
                "dbus",
                "dbus-daemon not installed (Debian package dbus-daemon)",
            );
        }
        bus
    }

    /// The server of `real_bus_calls_and_match_rules`: answers one Echo
    /// call from its loop, then sends a signal the client's match rule
    /// takes and one it does not.
    fn echo_once(mut server: Connection) -> Connection {
        let mut got = Vec::new();
        let mut echo = None;
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                server.read(&mut got).unwrap();
                echo = got
                    .iter()
                    .position(|m| m.is("org.misterstation.Test", "Echo"));
                echo.is_some()
            }),
            "no call"
        );
        let call = &got[echo.unwrap()];
        let reply = Message::method_return(call).with_body(call.body.clone());
        server.send(&reply).unwrap();
        let signal = Message::signal("/org/misterstation", PROPERTIES, "PropertiesChanged")
            .with_body(vec![
                Value::str("org.misterstation.Test"),
                Value::dict_sv([("Powered", Value::Bool(true))]),
                Value::Array("s".into(), vec![]),
            ]);
        server.send(&signal).unwrap();
        // a signal outside the client's match rule
        server
            .send(&Message::signal("/org/misterstation", "org.other", "Noise"))
            .unwrap();
        server
    }

    /// A value of every type the codec writes.
    fn every_type() -> Value {
        Value::Struct(vec![
            Value::Byte(1),
            Value::Bool(true),
            Value::I16(-3),
            Value::U16(4),
            Value::I32(-5),
            Value::U32(6),
            Value::I64(-7),
            Value::U64(8),
            Value::Double(2.5),
            Value::str("é"),
            Value::path("/a/b"),
            Value::Signature("a{sv}".into()),
            Value::variant(Value::Bytes(vec![1, 2, 3])),
            Value::dict_sv([("k", Value::Array("o".into(), vec![Value::path("/")]))]),
        ])
    }

    #[test]
    fn real_bus_calls_and_match_rules() {
        let Some(bus) = private_bus() else {
            return;
        };
        let address = bus.address.clone();
        let mut server = Connection::open(&address).unwrap();
        let mut client = Connection::open(&address).unwrap();
        assert!(server.unique_name().starts_with(':'));
        assert_ne!(server.unique_name(), client.unique_name());
        let reply = server
            .call(
                &Message::method_call(BUS_NAME, BUS_PATH, BUS_INTERFACE, "RequestName")
                    .with_body(vec![Value::str("org.misterstation.Test"), Value::U32(4)]),
                crate::test_support::WAIT,
            )
            .unwrap();
        assert_eq!(reply.body, [Value::U32(1)]); // primary owner
        client
            .call(
                &Message::add_match(
                    "type='signal',sender='org.misterstation.Test',interface='org.freedesktop.DBus.Properties'",
                ),
                crate::test_support::WAIT,
            )
            .unwrap();
        // the client calls the server; the server answers from its loop
        let unique = server.unique_name().to_owned();
        let t = std::thread::spawn(move || echo_once(server));
        let all = every_type();
        let reply = client
            .call(
                &Message::method_call(
                    "org.misterstation.Test",
                    "/",
                    "org.misterstation.Test",
                    "Echo",
                )
                .with_body(vec![all.clone()]),
                crate::test_support::WAIT,
            )
            .unwrap();
        assert_eq!(reply.body, [all]);
        assert_eq!(reply.sender.as_deref(), Some(unique.as_str()));
        let _server = t.join().unwrap();
        let mut got = Vec::new();
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                client.read(&mut got).unwrap();
                got.iter()
                    .any(|m: &Message| m.member.as_deref() == Some("PropertiesChanged"))
            }),
            "no signal"
        );
        assert!(!got.iter().any(|m| m.member.as_deref() == Some("Noise")));
        // the bus answers unknown names with an error
        let r = client.call(
            &Message::method_call("org.nobody", "/", "org.nobody", "X"),
            crate::test_support::WAIT,
        );
        assert_eq!(
            r.unwrap_err().remote_name(),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
    }

    #[test]
    fn standard_replies() {
        let mut call = Message::method_call(":1.1", "/x", PEER, "Ping");
        call.serial = 4;
        call.sender = Some(":1.2".into());
        let r = standard_reply(&call, None).unwrap();
        assert_eq!(r.kind, MessageType::MethodReturn);
        assert_eq!(r.reply_serial, Some(4));
        let mut call = Message::method_call(":1.1", "/x", INTROSPECTABLE, "Introspect");
        call.serial = 5;
        assert_eq!(
            standard_reply(&call, Some("<node/>")).unwrap().body,
            [Value::str("<node/>")]
        );
        assert!(standard_reply(&call, None).is_none());
    }
}
