//! Passwords and the security status of MiSTer Linux (not part of ES).
//!
//! * The root password is a SHA-crypt hash in `/etc/shadow` (`$5$`, as
//!   the image ships it; `$6$` is read too). [`set_root_password`] hashes
//!   it here (no `passwd`, no `chpasswd`) and replaces root's field only,
//!   atomically, keeping a backup in `/etc/shadow-` as `passwd` does.
//! * The Samba password is the `SAMBA_PASS` value of
//!   `/media/fat/linux/samba.sh`, which MiSTer's boot runs (`S91smb`) to
//!   feed `smbpasswd` (the Samba database is on tmpfs). MiSTerStation only
//!   edits that value, and runs `smbpasswd` itself when Samba is running.
//! * [`status`] is what the neutral security page shows: whether the root
//!   (and Samba) password is still the image's default `1` (checked as
//!   `security_fixes.sh` does: hashing `1` with the stored salt), whether
//!   the SSH host keys are the ones every install shares, and whether
//!   anonymous FTP may write. Each has its fix here
//!   ([`set_root_password`], [`regenerate_host_keys`],
//!   [`disable_anonymous_ftp_write`]).
//!
//! Every function blocks (hashing, files on the root file system, process
//! starts): menus call them on a worker or a [`Job`](super::services::Job).
//! SHA-crypt hashing costs 5000 rounds of SHA-256: a few tens of
//! milliseconds on the DE10-Nano (estimate); SHA-256 and the random salt
//! come from `ring`, already linked for TLS.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::Roots;
use super::atomic::write_atomic;
use super::persist;
use super::services::{
    self, Cmd, HOST_KEY_TYPES, Host, Result, SMBPASSWD, SSH_KEYGEN, ServiceError, ServiceState,
};

// ---------------------------------------------------------------------
// Base64
// ---------------------------------------------------------------------

const STD64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 (RFC 4648) without padding, as OpenSSH prints
/// fingerprints.
pub fn base64_encode_nopad(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let w = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..=chunk.len() {
            out.push(STD64[(w >> (18 - 6 * i) & 0x3f) as usize] as char);
        }
    }
    out
}

/// Standard base64, padding optional; `None` on any other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = STD64.iter().position(|&x| x == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------
// SHA-crypt
// ---------------------------------------------------------------------

/// The alphabet of crypt(3) hashes.
const CRYPT64: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

const ROUNDS_DEFAULT: u32 = 5000;
const ROUNDS_MIN: u32 = 1000;
const ROUNDS_MAX: u32 = 999_999_999;
const SALT_MAX: usize = 16;

/// The byte order of the encoded SHA-256 digest (Drepper's specification).
const ORDER_256: [(usize, usize, usize, usize); 11] = [
    (0, 10, 20, 4),
    (21, 1, 11, 4),
    (12, 22, 2, 4),
    (3, 13, 23, 4),
    (24, 4, 14, 4),
    (15, 25, 5, 4),
    (6, 16, 26, 4),
    (27, 7, 17, 4),
    (18, 28, 8, 4),
    (9, 19, 29, 4),
    (usize::MAX, 31, 30, 3),
];

/// The byte order of the encoded SHA-512 digest.
const ORDER_512: [(usize, usize, usize, usize); 22] = [
    (0, 21, 42, 4),
    (22, 43, 1, 4),
    (44, 2, 23, 4),
    (3, 24, 45, 4),
    (25, 46, 4, 4),
    (47, 5, 26, 4),
    (6, 27, 48, 4),
    (28, 49, 7, 4),
    (50, 8, 29, 4),
    (9, 30, 51, 4),
    (31, 52, 10, 4),
    (53, 11, 32, 4),
    (12, 33, 54, 4),
    (34, 55, 13, 4),
    (56, 14, 35, 4),
    (15, 36, 57, 4),
    (37, 58, 16, 4),
    (59, 17, 38, 4),
    (18, 39, 60, 4),
    (40, 61, 19, 4),
    (62, 20, 41, 4),
    (usize::MAX, usize::MAX, 63, 2),
];

fn digest(alg: &'static ring::digest::Algorithm, parts: &[&[u8]]) -> ring::digest::Digest {
    let mut ctx = ring::digest::Context::new(alg);
    for p in parts {
        ctx.update(p);
    }
    ctx.finish()
}

/// `len` bytes of `block` repeated.
fn repeat_to(block: &[u8], len: usize) -> Vec<u8> {
    block.iter().copied().cycle().take(len).collect()
}

/// crypt(3) with a `$5$` (SHA-256) or `$6$` (SHA-512) setting:
/// `$5$[rounds=N$]salt[$hash]`. The salt keeps 16 characters; rounds are
/// clamped to 1000..=999999999 and written back when given, as glibc
/// does. `None` for another scheme.
pub fn sha_crypt(password: &[u8], setting: &str) -> Option<String> {
    let (alg, scheme, mut rest, order): (_, _, _, &[(usize, usize, usize, usize)]) =
        if let Some(rest) = setting.strip_prefix("$5$") {
            (&ring::digest::SHA256, 5, rest, &ORDER_256)
        } else {
            (
                &ring::digest::SHA512,
                6,
                setting.strip_prefix("$6$")?,
                &ORDER_512,
            )
        };
    let mut rounds = ROUNDS_DEFAULT;
    let mut custom_rounds = false;
    if let Some(r) = rest.strip_prefix("rounds=")
        && let Some(end) = r.find('$')
        && let Ok(n) = r[..end].parse::<u64>()
    {
        rounds = n.clamp(u64::from(ROUNDS_MIN), u64::from(ROUNDS_MAX)) as u32;
        custom_rounds = true;
        rest = &r[end + 1..];
    }
    let salt_end = rest.find('$').unwrap_or(rest.len()).min(SALT_MAX);
    let salt = rest.get(..salt_end)?.as_bytes();
    let (p, s) = (password, salt);
    let size = alg.output_len();

    // B = H(P S P)
    let b = digest(alg, &[p, s, p]);
    // A = H(P S B-repeated, then B or P for each bit of len(P))
    let mut ctx = ring::digest::Context::new(alg);
    ctx.update(p);
    ctx.update(s);
    ctx.update(&repeat_to(b.as_ref(), p.len()));
    let mut n = p.len();
    while n > 0 {
        ctx.update(if n & 1 != 0 { b.as_ref() } else { p });
        n >>= 1;
    }
    let a = ctx.finish();
    // P' from H(P repeated len(P) times), S' from H(S repeated 16 + A[0])
    let mut ctx = ring::digest::Context::new(alg);
    for _ in 0..p.len() {
        ctx.update(p);
    }
    let p2 = repeat_to(ctx.finish().as_ref(), p.len());
    let mut ctx = ring::digest::Context::new(alg);
    for _ in 0..16 + usize::from(a.as_ref()[0]) {
        ctx.update(s);
    }
    let s2 = repeat_to(ctx.finish().as_ref(), s.len());

    let mut c = a.as_ref().to_vec();
    for i in 0..rounds {
        let mut ctx = ring::digest::Context::new(alg);
        ctx.update(if i & 1 != 0 { &p2 } else { &c });
        if i % 3 != 0 {
            ctx.update(&s2);
        }
        if i % 7 != 0 {
            ctx.update(&p2);
        }
        ctx.update(if i & 1 != 0 { &c } else { &p2 });
        c = ctx.finish().as_ref().to_vec();
    }
    debug_assert_eq!(c.len(), size);

    let mut out = format!("${scheme}$");
    if custom_rounds {
        out.push_str(&format!("rounds={rounds}$"));
    }
    out.push_str(std::str::from_utf8(s).ok()?);
    out.push('$');
    let byte = |i: usize| if i == usize::MAX { 0 } else { u32::from(c[i]) };
    for &(b2, b1, b0, chars) in order {
        let mut w = byte(b2) << 16 | byte(b1) << 8 | byte(b0);
        for _ in 0..chars {
            out.push(CRYPT64[(w & 0x3f) as usize] as char);
            w >>= 6;
        }
    }
    Some(out)
}

/// A new `$5$` hash of `password` with a random 16-character salt and the
/// default 5000 rounds (what the image's `passwd` writes).
pub fn hash_password(password: &str) -> Result<String> {
    use ring::rand::SecureRandom;
    let mut random = [0u8; SALT_MAX];
    ring::rand::SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| ServiceError::Invalid("no random numbers".into()))?;
    let salt: String = random
        .iter()
        .map(|b| CRYPT64[usize::from(b & 0x3f)] as char)
        .collect();
    sha_crypt(password.as_bytes(), &format!("$5${salt}"))
        .ok_or_else(|| ServiceError::Invalid("cannot hash".into()))
}

/// Whether `password` matches `hash`; `None` when the scheme is not
/// SHA-crypt.
pub fn verify(password: &str, hash: &str) -> Option<bool> {
    sha_crypt(password.as_bytes(), hash).map(|h| h == hash)
}

// ---------------------------------------------------------------------
// Root password
// ---------------------------------------------------------------------

const SHADOW: &str = "/etc/shadow";
const SHADOW_BACKUP: &str = "/etc/shadow-";

/// The image's root and Samba password.
pub const DEFAULT_ROOT_PASSWORD: &str = "1";
pub const DEFAULT_SAMBA_PASSWORD: &str = "1";
/// The Samba user of `samba.sh`.
pub const SAMBA_USER: &str = "root";

/// Root's password field in an `/etc/shadow` text.
pub fn root_hash_in(shadow: &str) -> Option<&str> {
    shadow.lines().find_map(|l| {
        let mut fields = l.split(':');
        (fields.next() == Some("root")).then(|| fields.next())?
    })
}

/// Root's password field of `/etc/shadow` (MiSTerStation runs as root).
pub fn root_hash(roots: &Roots) -> Option<String> {
    let text = std::fs::read_to_string(roots.map(SHADOW)).ok()?;
    root_hash_in(&text).map(str::to_owned)
}

/// A hash `/etc/shadow` can hold: no field or line separator.
fn valid_hash(hash: &str) -> bool {
    !hash.is_empty() && !hash.contains([':', '\n', '\r', '\0'])
}

/// `shadow` with root's password field replaced by `hash`, every other
/// byte kept. Refused when the file does not look like a shadow file
/// (each line `name:password:...` with 9 fields) or has no root line.
pub fn replace_root_hash(shadow: &str, hash: &str) -> Result<String> {
    if !valid_hash(hash) {
        return Err(ServiceError::Invalid("invalid password hash".into()));
    }
    let mut out = String::with_capacity(shadow.len() + hash.len());
    let mut replaced = false;
    for line in shadow.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        if body.is_empty() {
            out.push_str(line);
            continue;
        }
        if body.split(':').count() != 9 {
            return Err(ServiceError::Invalid("/etc/shadow is malformed".into()));
        }
        if !replaced && body.starts_with("root:") {
            let rest = &body[5..];
            let after = &rest[rest.find(':').expect("9 fields")..];
            out.push_str("root:");
            out.push_str(hash);
            out.push_str(after);
            out.push_str(&line[body.len()..]);
            replaced = true;
        } else {
            out.push_str(line);
        }
    }
    if !replaced {
        return Err(ServiceError::Invalid("no root entry in /etc/shadow".into()));
    }
    Ok(out)
}

/// A password the menus accept: 1 to 128 characters, no control
/// character.
fn check_password(password: &str) -> Result<()> {
    if password.is_empty() || password.chars().count() > 128 {
        return Err(ServiceError::Invalid(
            "the password must have 1 to 128 characters".into(),
        ));
    }
    if password.chars().any(char::is_control) {
        return Err(ServiceError::Invalid(
            "invalid character in the password".into(),
        ));
    }
    Ok(())
}

/// Sets root's password: hashes it (`$5$`, random salt), checks the hash,
/// writes `/etc/shadow` (backup in `/etc/shadow-`, mode 0600) on the root
/// remounted read-write, and saves the hash for after Linux updates
/// ([`persist`]). The password change date is left as it is: with no
/// clock (1970) `passwd` would store day 0, which means "must change".
pub fn set_root_password(host: &Host<'_>, password: &str) -> Result<()> {
    check_password(password)?;
    let hash = hash_password(password)?;
    if verify(password, &hash) != Some(true) {
        return Err(ServiceError::Invalid("password hash check failed".into()));
    }
    set_root_hash(host, &hash)?;
    if let Err(e) = persist::record_root_hash(&host.roots, &hash) {
        log::warn!("MiSTer: cannot save the root password for Linux updates: {e}");
    }
    log::info!("MiSTer: root password changed");
    Ok(())
}

/// Writes `hash` as root's password field (also the re-application after
/// a Linux update).
pub(crate) fn set_root_hash(host: &Host<'_>, hash: &str) -> Result<()> {
    let path = host.path(SHADOW);
    let old = std::fs::read_to_string(&path)?;
    let new = replace_root_hash(&old, hash)?;
    if new == old {
        return Ok(());
    }
    host.with_root(|| {
        write_atomic(&host.path(SHADOW_BACKUP), old.as_bytes(), Some(0o600))?;
        write_atomic(&path, new.as_bytes(), Some(0o600))
    })?;
    Ok(())
}

/// What a password check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordCheck {
    /// Still the image's default (`1`).
    Default,
    Changed,
    /// No password at all (empty field).
    Empty,
    /// Unreadable, or a scheme other than SHA-crypt.
    Unknown,
}

/// [`verify`] of the image's root password against `hash`, remembered
/// for the last hash (wave 6, I): SHA-crypt's 5,000 rounds cost tens of
/// milliseconds on the DE10-Nano (estimate) and SECURITY checks the same
/// hash at every opening. One entry (the hash, about 60 bytes), only once
/// SECURITY was opened.
fn verify_default_root_password(hash: &str) -> Option<bool> {
    static LAST: Mutex<Option<(String, Option<bool>)>> = Mutex::new(None);
    if let Some((h, result)) = LAST.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
        && h == hash
    {
        return *result;
    }
    let result = verify(DEFAULT_ROOT_PASSWORD, hash);
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((hash.to_owned(), result));
    result
}

/// Checks root's password as `security_fixes.sh` does.
pub fn root_password_check(roots: &Roots) -> PasswordCheck {
    match root_hash(roots) {
        None => PasswordCheck::Unknown,
        Some(h) if h.is_empty() => PasswordCheck::Empty,
        Some(h) => match verify_default_root_password(&h) {
            Some(true) => PasswordCheck::Default,
            Some(false) => PasswordCheck::Changed,
            None => PasswordCheck::Unknown,
        },
    }
}

// ---------------------------------------------------------------------
// Samba password
// ---------------------------------------------------------------------

const SAMBA_SH: &str = "/media/fat/linux/samba.sh";
const SAMBA_SH_OFF: &str = "/media/fat/linux/_samba.sh";

/// A `samba.sh` for `user` and `password` (the value single-quoted; see
/// [`check_samba_password`]): what MiSTerStation writes when there is no
/// `samba.sh` nor `_samba.sh` to edit.
pub fn samba_sh(user: &str, password: &str) -> String {
    format!(
        "#!/bin/sh\n\nSAMBA_USER={user}\nSAMBA_PASS='{password}'\n\n\
         printf '%s\\n%s\\n' \"$SAMBA_PASS\" \"$SAMBA_PASS\" | smbpasswd -a -s \"$SAMBA_USER\"\n"
    )
}

/// The shell word starting `text` (concatenated unquoted, single- and
/// double-quoted parts), unquoted; `None` when it needs an expansion
/// (`$`, `` ` ``) or a quote is not closed.
fn shell_word(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | ';' | '&' | '|' | '#' | '<' | '>' | '(' | ')' => break,
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    x => out.push(x),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '$' | '`' => return None,
                    '\\' => match chars.next()? {
                        x @ ('$' | '`' | '"' | '\\') => out.push(x),
                        '\n' => {}
                        x => {
                            out.push('\\');
                            out.push(x);
                        }
                    },
                    x => out.push(x),
                }
            },
            '\\' => match chars.next() {
                Some('\n') | None => {}
                Some(x) => out.push(x),
            },
            '$' | '`' => return None,
            x => out.push(x),
        }
    }
    Some(out)
}

/// The value of the last `NAME=value` assignment line of a shell script.
pub fn shell_assignment(script: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    let mut value = None;
    for line in script.lines() {
        if let Some(rest) = line.trim_start().strip_prefix(&prefix) {
            value = Some(shell_word(rest));
        }
    }
    value.flatten()
}

/// The Samba user and password of `samba.sh` (else `_samba.sh`).
pub fn samba_credentials(roots: &Roots) -> Option<(String, String)> {
    let text = std::fs::read_to_string(roots.map(SAMBA_SH))
        .or_else(|_| std::fs::read_to_string(roots.map(SAMBA_SH_OFF)))
        .ok()?;
    let user = shell_assignment(&text, "SAMBA_USER").unwrap_or_else(|| SAMBA_USER.into());
    let password = shell_assignment(&text, "SAMBA_PASS")?;
    Some((user, password))
}

/// Checks the Samba password: 1 to 128 printable ASCII characters,
/// without space, quotes, `\`, `$`, `` ` `` or the glob characters `*?[`.
/// The image's `samba.sh` passes it through an unquoted `echo
/// $SAMBA_PASS`, which would split or expand those.
pub fn check_samba_password(password: &str) -> Result<()> {
    let ok = !password.is_empty()
        && password.len() <= 128
        && password
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"'\"\\$`*?[".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(ServiceError::Invalid(
            "the Samba password must have 1 to 128 printable characters, without spaces, quotes or \\ $ ` * ? [".into(),
        ))
    }
}

/// `script` with its last `SAMBA_PASS=` line set to `password`
/// (single-quoted, indentation kept).
pub fn edit_samba_pass(script: &str, password: &str) -> Result<String> {
    let mut last = None;
    let mut offset = 0;
    for line in script.split_inclusive('\n') {
        if line.trim_start().starts_with("SAMBA_PASS=") {
            last = Some((offset, line));
        }
        offset += line.len();
    }
    let (at, line) =
        last.ok_or_else(|| ServiceError::Invalid("no SAMBA_PASS in samba.sh".into()))?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    Ok(format!(
        "{}{indent}SAMBA_PASS='{password}'{eol}{}",
        &script[..at],
        &script[at + line.len()..]
    ))
}

/// Sets the Samba password in `samba.sh` (else `_samba.sh`; a new
/// `_samba.sh` when there is neither, Samba being off then), and applies
/// it now with `smbpasswd` when Samba is running.
pub fn set_samba_password(host: &Host<'_>, password: &str) -> Result<()> {
    check_samba_password(password)?;
    let on = host.path(SAMBA_SH);
    let path = if on.is_file() {
        on
    } else {
        host.path(SAMBA_SH_OFF)
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => edit_samba_pass(&t, password)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => samba_sh(SAMBA_USER, password),
        Err(e) => return Err(e.into()),
    };
    write_atomic(&path, text.as_bytes(), None)?;
    if services::processes_named(&host.roots, &["smbd"]).is_empty() {
        return Ok(());
    }
    let (user, _) = samba_credentials(&host.roots).unwrap_or((SAMBA_USER.into(), String::new()));
    run_smbpasswd(host, &user, password)
}

/// `smbpasswd -a -s <user>`, the password twice on its standard input.
pub(crate) fn run_smbpasswd(host: &Host<'_>, user: &str, password: &str) -> Result<()> {
    let program = host.path(SMBPASSWD);
    let out = host.exec.run(&Cmd {
        program: program.clone(),
        args: vec!["-a".into(), "-s".into(), user.into()],
        stdin: Some(format!("{password}\n{password}\n").into_bytes()),
        ..Cmd::default()
    })?;
    services::check(&program, &out)
}

/// Checks the Samba password of `samba.sh`/`_samba.sh`; `None` when there
/// is neither.
pub fn samba_password_check(roots: &Roots) -> Option<PasswordCheck> {
    if !roots.map(SAMBA_SH).is_file() && !roots.map(SAMBA_SH_OFF).is_file() {
        return None;
    }
    Some(match samba_credentials(roots) {
        Some((_, p)) if p == DEFAULT_SAMBA_PASSWORD => PasswordCheck::Default,
        Some((_, p)) if p.is_empty() => PasswordCheck::Empty,
        Some(_) => PasswordCheck::Changed,
        None => PasswordCheck::Unknown,
    })
}

// ---------------------------------------------------------------------
// SSH host keys
// ---------------------------------------------------------------------

/// SHA-256 fingerprints of the host keys every MiSTer install shares
/// (shipped in the SD installer's `addon.tar` and in the Linux image,
/// release 260912: RSA as `security_fixes.sh` checks it, then ECDSA,
/// ED25519 and DSA).
pub const SHARED_HOST_KEYS: [&str; 4] = [
    "SHA256:eDrKAiW7GupcPO/m5f3Rwuo2lJeOPemY7do8nomM5bY",
    "SHA256:H+ACi6DPoz55a51/Ym3DrUNpHU/OEaFoAl5DqerRhko",
    "SHA256:FqNJOsj3FLUoMQxgn+cqGoXvVfENmVK4QFoSCMKl2lU",
    "SHA256:ZJP+2P5b0gH+KQ1QW9wHdSEDpZvibL3gUQSBbn4Uo7Q",
];

/// The OpenSSH fingerprint (`SHA256:` + base64 of the key blob's SHA-256)
/// of a public key line (`type base64 comment`).
pub fn fingerprint(public_key: &str) -> Option<String> {
    let blob = base64_decode(public_key.split_ascii_whitespace().nth(1)?)?;
    let d = digest(&ring::digest::SHA256, &[&blob]);
    Some(format!("SHA256:{}", base64_encode_nopad(d.as_ref())))
}

/// A host key of `/etc/ssh`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// `ssh_host_rsa_key.pub`...
    pub file: String,
    pub fingerprint: String,
    /// One of [`SHARED_HOST_KEYS`].
    pub shared: bool,
}

/// The host keys of `/etc/ssh` (their `.pub` files), sorted by file name.
pub fn host_keys(roots: &Roots) -> Vec<HostKey> {
    let Ok(dir) = std::fs::read_dir(roots.map("/etc/ssh")) else {
        return Vec::new();
    };
    let mut keys: Vec<HostKey> = dir
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            if !(file.starts_with("ssh_host_") && file.ends_with("_key.pub")) {
                return None;
            }
            let fp = fingerprint(&std::fs::read_to_string(e.path()).ok()?)?;
            Some(HostKey {
                shared: SHARED_HOST_KEYS.contains(&fp.as_str()),
                fingerprint: fp,
                file,
            })
        })
        .collect();
    keys.sort_by(|a, b| a.file.cmp(&b.file));
    keys
}

/// Where new host keys are generated before they replace the old ones
/// (on the root file system, so the moves are renames).
const KEYGEN_PREFIX: &str = "/etc/ssh/.misterstation-keygen";

/// Replaces every SSH host key with new ones: `ssh-keygen -A -f <prefix>`
/// generates them in a directory of their own (several seconds for RSA on
/// the DE10-Nano, estimate), then each one is renamed over the old key
/// and the old keys of other types (the shared DSA key) are removed, so a
/// failed generation leaves the old keys in place (`security_fixes.sh`
/// deletes them first). A running `sshd` is told to reload (`SIGHUP`).
pub fn regenerate_host_keys(host: &Host<'_>) -> Result<()> {
    let ssh_dir = host.path("/etc/ssh");
    let prefix = host.path(KEYGEN_PREFIX);
    let new_dir = prefix.join("etc/ssh");
    host.with_root(|| -> std::io::Result<Result<()>> {
        let _ = std::fs::remove_dir_all(&prefix);
        std::fs::create_dir_all(&new_dir)?;
        let keygen = host.path(SSH_KEYGEN);
        let mut cmd = Cmd::new(&keygen, &["-A", "-f"]);
        cmd.args.push(prefix.to_string_lossy().into_owned());
        cmd.umask = Some(0o077);
        let out = host.exec.run(&cmd)?;
        let result = services::check(&keygen, &out).and_then(|()| {
            let new: Vec<PathBuf> = key_files(&new_dir);
            let complete = HOST_KEY_TYPES
                .iter()
                .all(|t| new_dir.join(format!("ssh_host_{t}_key")).is_file());
            if !complete {
                return Err(ServiceError::Missing(new_dir.join("ssh_host_rsa_key")));
            }
            let names: Vec<_> = new.iter().filter_map(|p| p.file_name()).collect();
            for old in key_files(&ssh_dir) {
                if !old.file_name().is_some_and(|n| names.contains(&n)) {
                    std::fs::remove_file(&old)?;
                }
            }
            for file in &new {
                std::fs::rename(file, ssh_dir.join(file.file_name().expect("file")))?;
            }
            Ok(())
        });
        let _ = std::fs::remove_dir_all(&prefix);
        Ok(result)
    })??;
    log::info!("MiSTer: SSH host keys regenerated");
    services::reload_sshd(host)
}

/// The `ssh_host_*` files of `dir`.
fn key_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("ssh_host_"))
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

// ---------------------------------------------------------------------
// Anonymous FTP
// ---------------------------------------------------------------------

const PROFTPD_CONF: &str = "/etc/proftpd.conf";

/// What anonymous FTP users may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnonymousFtp {
    /// No `<Anonymous>` section, or its logins are denied.
    Off,
    ReadOnly,
    /// A `<Limit WRITE>` of the `<Anonymous>` section allows everyone (the
    /// image's default).
    Write,
}

/// A configuration line's directive, lowercased, comments and blanks
/// skipped.
fn directive(line: &str) -> Option<(String, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let word_end = t.find(char::is_whitespace).unwrap_or(t.len());
    Some((t[..word_end].to_ascii_lowercase(), t[word_end..].trim()))
}

/// Walks the `<Anonymous>` sections of a `proftpd.conf`, calling `f` with
/// each line's index, the commands of the enclosing `<Limit>` (lowercased),
/// and the line's directive.
fn walk_anonymous(conf: &str, mut f: impl FnMut(usize, &[String], &str)) -> bool {
    let mut in_anon = 0usize;
    let mut limits: Vec<Vec<String>> = Vec::new();
    let mut found = false;
    for (i, line) in conf.lines().enumerate() {
        let Some((word, args)) = directive(line) else {
            continue;
        };
        match word.as_str() {
            "<anonymous" => {
                in_anon += 1;
                found = true;
            }
            "</anonymous>" => {
                in_anon = in_anon.saturating_sub(1);
                limits.clear();
            }
            "<limit" if in_anon > 0 => limits.push(
                args.trim_end_matches('>')
                    .split_ascii_whitespace()
                    .map(str::to_ascii_lowercase)
                    .collect(),
            ),
            "</limit>" if in_anon > 0 => {
                limits.pop();
            }
            _ if in_anon > 0 => {
                if let Some(cmds) = limits.last() {
                    f(i, cmds, &word);
                }
            }
            _ => {}
        }
    }
    found
}

/// What anonymous users may do with this `proftpd.conf`.
pub fn anonymous_ftp_in(conf: &str) -> AnonymousFtp {
    let (mut write, mut login_denied) = (false, false);
    let found = walk_anonymous(conf, |_, cmds, word| {
        let has = |c: &str| cmds.iter().any(|x| x == c);
        match word {
            "allowall" if has("write") => write = true,
            "denyall" if has("login") => login_denied = true,
            _ => {}
        }
    });
    if !found || login_denied {
        AnonymousFtp::Off
    } else if write {
        AnonymousFtp::Write
    } else {
        AnonymousFtp::ReadOnly
    }
}

/// `conf` with the `AllowAll` of the `<Limit WRITE>` sections of its
/// `<Anonymous>` section made `DenyAll`: anonymous users can still read.
pub fn deny_anonymous_write(conf: &str) -> String {
    let mut lines_to_change = Vec::new();
    walk_anonymous(conf, |i, cmds, word| {
        if word == "allowall" && cmds.iter().any(|c| c == "write") {
            lines_to_change.push(i);
        }
    });
    let mut out = String::with_capacity(conf.len());
    for (i, line) in conf.split_inclusive('\n').enumerate() {
        if lines_to_change.contains(&i) {
            let start = line.len() - line.trim_start().len();
            let word_end = start
                + line[start..]
                    .find(char::is_whitespace)
                    .unwrap_or(line.len() - start);
            out.push_str(&line[..start]);
            out.push_str("DenyAll");
            out.push_str(&line[word_end..]);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// What anonymous FTP users may do; `None` without `/etc/proftpd.conf`.
pub fn anonymous_ftp(roots: &Roots) -> Option<AnonymousFtp> {
    std::fs::read_to_string(roots.map(PROFTPD_CONF))
        .ok()
        .map(|c| anonymous_ftp_in(&c))
}

/// Denies writes to anonymous FTP users (`/etc/proftpd.conf`, root
/// remounted read-write), tells a running `proftpd` to reload (`SIGHUP`),
/// and saves the choice so that it is applied again after a Linux update
/// ([`persist`]).
pub fn disable_anonymous_ftp_write(host: &Host<'_>) -> Result<()> {
    deny_anonymous_ftp_write(host)?;
    if let Err(e) = persist::record_anonymous_ftp_write_denied(&host.roots) {
        log::warn!("MiSTer: cannot save the anonymous FTP choice for Linux updates: {e}");
    }
    Ok(())
}

/// The edit of [`disable_anonymous_ftp_write`] (also the re-application
/// after a Linux update).
pub(crate) fn deny_anonymous_ftp_write(host: &Host<'_>) -> Result<()> {
    let path = host.path(PROFTPD_CONF);
    let conf = std::fs::read_to_string(&path)?;
    let edited = deny_anonymous_write(&conf);
    if edited == conf {
        return Ok(());
    }
    host.with_root(|| write_atomic(&path, edited.as_bytes(), None))?;
    for p in services::processes_named(&host.roots, &["proftpd"]) {
        if p.ppid == 1 {
            host.exec.signal(p.pid, libc::SIGHUP)?;
        }
    }
    log::info!("MiSTer: anonymous FTP write denied");
    Ok(())
}

// ---------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------

/// What the security page shows. Neutral: the state, and a fix for each
/// item, never a warning by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityStatus {
    pub root_password: PasswordCheck,
    /// `None` without `samba.sh` nor `_samba.sh`.
    pub samba_password: Option<PasswordCheck>,
    pub host_keys: Vec<HostKey>,
    /// `None` without `/etc/proftpd.conf`.
    pub anonymous_ftp: Option<AnonymousFtp>,
    pub services: Vec<ServiceState>,
}

impl SecurityStatus {
    /// Whether one of the host keys is a shared one.
    pub fn shared_host_keys(&self) -> bool {
        self.host_keys.iter().any(|k| k.shared)
    }
}

/// Collects the security status (reads `/etc/shadow`, `samba.sh`, the
/// host public keys, `proftpd.conf`, scans `/proc` once; hashes `1`
/// once: a few tens of milliseconds, on a worker).
pub fn status(roots: &Roots) -> SecurityStatus {
    SecurityStatus {
        root_password: root_password_check(roots),
        samba_password: samba_password_check(roots),
        host_keys: host_keys(roots),
        anonymous_ftp: anonymous_ftp(roots),
        services: services::states(roots),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::services::tests::{FIXTURES, Fixture};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_remembered_default_password_check_agrees_with_verify() {
        let default = "$5$vA/C74d1Vvtc0$xi.F5/06r8/go4HQFf/2GcjcRGQ9feD9UDTo51xuJi8";
        let changed = sha_crypt(b"other", "$5$saltstring").unwrap();
        for hash in [
            default, &changed, default, default, "$1$md5", &changed, "$1$md5",
        ] {
            assert_eq!(
                verify_default_root_password(hash),
                verify(DEFAULT_ROOT_PASSWORD, hash),
                "{hash}"
            );
        }
        assert_eq!(verify_default_root_password(default), Some(true));
        assert_eq!(verify_default_root_password(&changed), Some(false));
        assert_eq!(verify_default_root_password("$1$md5"), None);
    }

    #[test]
    fn sha_crypt_matches_glibc() {
        // the image's root hash of "1"
        assert_eq!(
            sha_crypt(b"1", "$5$vA/C74d1Vvtc0").as_deref(),
            Some("$5$vA/C74d1Vvtc0$xi.F5/06r8/go4HQFf/2GcjcRGQ9feD9UDTo51xuJi8")
        );
        // Drepper's test vectors, checked with `openssl passwd`
        let cases = [
            (
                "Hello world!",
                "$5$saltstring",
                "$5$saltstring$5B8vYYiY.CVt1RlTTf8KbXBH3hsxY/GNooZaBBGWEc5",
            ),
            (
                "Hello world!",
                "$5$rounds=10000$saltstringsaltstring",
                "$5$rounds=10000$saltstringsaltst$3xv.VbSHBb41AL9AvLeujZkZRBAwqFMz2.opqey6IcA",
            ),
            (
                "Hello world!",
                "$5$rounds=10$roundstoolow",
                "$5$rounds=1000$roundstoolow$BiO0thfsibXRWnVAhxypb/bDS/8S0KICVgPbqzirYmC",
            ),
            (
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "$5$saltstringsaltstringXX",
                "$5$saltstringsaltst$lh9qXS8gOtFuarop0AOmeWQ/jwQJMqRi8WWZRb5uIq6",
            ),
            (
                "Hello world!",
                "$6$saltstring",
                "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1",
            ),
            (
                "This is just a test",
                "$6$rounds=5000$toolongsaltstring",
                "$6$rounds=5000$toolongsaltstrin$lQ8jolhgVRVhY4b5pZKaysCLi0QBxGoNeKQzQ3glMhwllF7oGDZxUhx1yxdYcz/e1JSbq3y6JMxxl8audkUEm0",
            ),
            (
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "$6$xy",
                "$6$xy$fXf8tA8KnXZTrb7JCdtwV/Eb6o04U8jfHmBCCfSO28zCkKjMb8iiKILzlpVDecgLwOda7iF1x6ilcu2UgmGz./",
            ),
        ];
        for (password, setting, expected) in cases {
            assert_eq!(
                sha_crypt(password.as_bytes(), setting).as_deref(),
                Some(expected),
                "{setting}"
            );
            // a full hash is its own setting
            assert_eq!(verify(password, expected), Some(true));
            assert_eq!(verify("wrong", expected), Some(false));
        }
        assert_eq!(sha_crypt(b"1", "$1$abc"), None);
        assert_eq!(verify("1", "*"), None);
    }

    #[test]
    fn new_hashes_are_salted_and_verify() {
        let a = hash_password("secret").unwrap();
        let b = hash_password("secret").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("$5$"));
        assert_eq!(a.split('$').nth(2).unwrap().len(), 16);
        assert_eq!(a.len(), 3 + 16 + 1 + 43);
        assert_eq!(verify("secret", &a), Some(true));
    }

    #[test]
    fn base64_round_trips() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            let enc = base64_encode_nopad(data);
            assert_eq!(base64_decode(&enc).unwrap(), data);
        }
        assert_eq!(base64_encode_nopad(b"foob"), "Zm9vYg");
        assert_eq!(base64_decode("Zm9vYg==").unwrap(), b"foob");
        assert_eq!(base64_decode("Zm9v!"), None);
    }

    #[test]
    fn shadow_root_field_is_replaced_alone() {
        let shadow = std::fs::read_to_string(Path::new(FIXTURES).join("etc/shadow")).unwrap();
        assert_eq!(
            root_hash_in(&shadow),
            Some("$5$vA/C74d1Vvtc0$xi.F5/06r8/go4HQFf/2GcjcRGQ9feD9UDTo51xuJi8")
        );
        let new = replace_root_hash(&shadow, "$5$abc$def").unwrap();
        assert!(new.starts_with("root:$5$abc$def:::::::\ndaemon:*:::::::\n"));
        assert_eq!(
            new.len(),
            shadow.len() - root_hash_in(&shadow).unwrap().len() + 10
        );
        assert_eq!(new.lines().count(), shadow.lines().count());
        // refused inputs
        assert!(replace_root_hash(&shadow, "a:b").is_err());
        assert!(replace_root_hash(&shadow, "").is_err());
        assert!(replace_root_hash("daemon:*:::::::\n", "$5$x$y").is_err());
        assert!(replace_root_hash("root:x:1\n", "$5$x$y").is_err());
        assert!(replace_root_hash("garbage\n", "$5$x$y").is_err());
    }

    #[test]
    fn root_password_change_end_to_end() {
        let f = Fixture::new();
        assert_eq!(root_password_check(&f.roots), PasswordCheck::Default);
        let old = f.read(SHADOW);
        set_root_password(&f.host(), "n3w pass").unwrap();
        assert_eq!(root_password_check(&f.roots), PasswordCheck::Changed);
        let hash = root_hash(&f.roots).unwrap();
        assert_eq!(verify("n3w pass", &hash), Some(true));
        assert_eq!(f.read(SHADOW_BACKUP), old);
        for p in [SHADOW, SHADOW_BACKUP] {
            let mode = std::fs::metadata(f.roots.map(p))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{p}");
        }
        assert_eq!(f.remounts(), 2);
        // saved for after a Linux update
        assert_eq!(persist::load(&f.roots).unwrap().root_hash, Some(hash));
        // refused passwords: nothing written
        for bad in ["", "a\nb", &"x".repeat(129)] {
            assert!(set_root_password(&f.host(), bad).is_err());
        }
        assert_eq!(f.remounts(), 2);
    }

    #[test]
    fn empty_and_unknown_root_passwords() {
        let f = Fixture::new();
        std::fs::write(f.roots.map(SHADOW), "root::::::::\n").unwrap();
        assert_eq!(root_password_check(&f.roots), PasswordCheck::Empty);
        std::fs::write(f.roots.map(SHADOW), "root:$1$md5$x:::::::\n").unwrap();
        assert_eq!(root_password_check(&f.roots), PasswordCheck::Unknown);
        std::fs::remove_file(f.roots.map(SHADOW)).unwrap();
        assert_eq!(root_password_check(&f.roots), PasswordCheck::Unknown);
    }

    #[test]
    fn shell_assignments() {
        let s = "SAMBA_USER=root\nSAMBA_PASS=1\n";
        assert_eq!(shell_assignment(s, "SAMBA_PASS").as_deref(), Some("1"));
        assert_eq!(shell_assignment(s, "SAMBA_USER").as_deref(), Some("root"));
        let cases = [
            ("X='a b'", Some("a b")),
            ("X=\"a\\\"b\"", Some("a\"b")),
            ("X=a\\ b # comment", Some("a b")),
            ("X='a'\"b\"c", Some("abc")),
            ("  X=v;echo", Some("v")),
            ("X=", Some("")),
            ("X=$HOME", None),
            ("X=\"$HOME\"", None),
            ("X='open", None),
        ];
        for (line, expected) in cases {
            assert_eq!(shell_assignment(line, "X").as_deref(), expected, "{line}");
        }
        // the last assignment wins; others are not matched
        assert_eq!(
            shell_assignment("X=1\nXY=2\n# X=3\nX=4\n", "X").as_deref(),
            Some("4")
        );
    }

    #[test]
    fn release_samba_sh_and_ours_agree() {
        let shipped = std::fs::read_to_string(Path::new(FIXTURES).join("linux/_samba.sh")).unwrap();
        assert_eq!(
            shell_assignment(&shipped, "SAMBA_PASS").as_deref(),
            Some("1")
        );
        let ours = samba_sh("root", "pa;ss");
        assert_eq!(
            shell_assignment(&ours, "SAMBA_PASS").as_deref(),
            Some("pa;ss")
        );
        assert_eq!(
            shell_assignment(&ours, "SAMBA_USER").as_deref(),
            Some("root")
        );
        let edited = edit_samba_pass(&shipped, "s3cret!").unwrap();
        assert_eq!(
            shell_assignment(&edited, "SAMBA_PASS").as_deref(),
            Some("s3cret!")
        );
        assert_eq!(edited.lines().count(), shipped.lines().count());
        assert!(edit_samba_pass("#!/bin/sh\n", "x").is_err());
        assert_eq!(
            edit_samba_pass("  SAMBA_PASS=1", "x").unwrap(),
            "  SAMBA_PASS='x'"
        );
    }

    #[test]
    fn samba_password_rules() {
        assert!(check_samba_password("Abc-123_!@#%^&()=+,.:;<>{}|~/").is_ok());
        for bad in [
            "", "a b", "a'b", "a\"b", "a\\b", "$x", "`x`", "a*", "a?", "a[", "é",
        ] {
            assert!(check_samba_password(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn samba_password_is_written_and_applied_when_running() {
        let f = Fixture::new();
        let h = f.host();
        assert_eq!(samba_password_check(&f.roots), Some(PasswordCheck::Default));
        // Samba off: _samba.sh is edited, nothing run
        set_samba_password(&h, "s3cret").unwrap();
        assert_eq!(
            samba_credentials(&f.roots),
            Some(("root".into(), "s3cret".into()))
        );
        assert!(f.exec.programs().is_empty());
        assert_eq!(samba_password_check(&f.roots), Some(PasswordCheck::Changed));
        // running: smbpasswd now
        std::fs::rename(f.roots.map(SAMBA_SH_OFF), f.roots.map(SAMBA_SH)).unwrap();
        f.exec.add_process("smbd", 1);
        set_samba_password(&h, "other").unwrap();
        assert!(f.read(SAMBA_SH).contains("SAMBA_PASS='other'"));
        assert_eq!(f.exec.programs(), ["smbpasswd -a -s root"]);
        assert_eq!(
            f.exec.runs.lock().unwrap()[0].stdin.as_deref(),
            Some(&b"other\nother\n"[..])
        );
        // no file at all: a new _samba.sh
        std::fs::remove_file(f.roots.map(SAMBA_SH)).unwrap();
        assert_eq!(samba_password_check(&f.roots), None);
        set_samba_password(&h, "x").unwrap();
        assert!(f.roots.map(SAMBA_SH_OFF).is_file());
        // no root remount for any of it (exFAT)
        assert_eq!(f.remounts(), 0);
    }

    #[test]
    fn shared_host_keys_are_recognized() {
        let f = Fixture::new();
        let keys = host_keys(&f.roots);
        assert_eq!(
            keys.iter().map(|k| k.file.as_str()).collect::<Vec<_>>(),
            [
                "ssh_host_dsa_key.pub",
                "ssh_host_ecdsa_key.pub",
                "ssh_host_ed25519_key.pub",
                "ssh_host_rsa_key.pub"
            ]
        );
        assert!(keys.iter().all(|k| k.shared));
        assert_eq!(keys[3].fingerprint, SHARED_HOST_KEYS[0]);
        let other =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBXbW5ITgbHCmIuNEu0CHRqQ6jKsWmXZK0lQV1hKDHXU x";
        assert!(!SHARED_HOST_KEYS.contains(&fingerprint(other).unwrap().as_str()));
        assert_eq!(fingerprint("ssh-rsa"), None);
    }

    #[test]
    fn host_keys_are_replaced_only_once_generated() {
        let f = Fixture::new();
        let h = f.host();
        let sshd = f.exec.add_process("sshd", 1);
        // ssh-keygen fails: the old keys stay
        f.exec.status.lock().unwrap().push(("ssh-keygen".into(), 1));
        assert!(regenerate_host_keys(&h).is_err());
        assert_eq!(host_keys(&f.roots).len(), 4);
        assert!(!f.roots.map(KEYGEN_PREFIX).exists());
        f.exec.status.lock().unwrap().clear();

        // a fake ssh-keygen: writes new keys under the prefix
        let prefix = f.roots.map(KEYGEN_PREFIX).join("etc/ssh");
        let new_pub = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBXbW5ITgbHCmIuNEu0CHRqQ6jKsWmXZK0lQV1hKDHXU root@MiSTer\n";
        let write_keys = || {
            for t in HOST_KEY_TYPES {
                std::fs::write(prefix.join(format!("ssh_host_{t}_key")), "new").unwrap();
                std::fs::write(prefix.join(format!("ssh_host_{t}_key.pub")), new_pub).unwrap();
            }
        };
        // ssh-keygen as an exec that writes the keys before recording
        struct KeygenExec<'a, F: Fn() + Sync> {
            inner: &'a crate::app::mister::system::services::tests::FakeExec,
            write: F,
        }
        impl<F: Fn() + Sync> services::Exec for KeygenExec<'_, F> {
            fn run(&self, cmd: &Cmd) -> std::io::Result<services::Output> {
                (self.write)();
                self.inner.run(cmd)
            }
            fn signal(&self, pid: u32, sig: i32) -> std::io::Result<()> {
                self.inner.signal(pid, sig)
            }
            fn sleep(&self, d: std::time::Duration) {
                self.inner.sleep(d)
            }
        }
        let exec = KeygenExec {
            inner: &f.exec,
            write: write_keys,
        };
        let h2 = Host {
            exec: &exec,
            ..f.host()
        };
        regenerate_host_keys(&h2).unwrap();
        let keys = host_keys(&f.roots);
        assert_eq!(keys.len(), 3, "the shared DSA key is gone");
        assert!(keys.iter().all(|k| !k.shared));
        assert_eq!(
            f.read("/etc/ssh/ssh_host_rsa_key"),
            "new",
            "private keys replaced too"
        );
        assert!(!f.roots.map(KEYGEN_PREFIX).exists());
        let runs = f.exec.runs.lock().unwrap();
        let last = runs.last().unwrap();
        assert_eq!(last.args[..2], ["-A", "-f"]);
        assert_eq!(last.umask, Some(0o077));
        drop(runs);
        // sshd reloads
        assert!(
            f.exec
                .signals
                .lock()
                .unwrap()
                .contains(&(sshd, libc::SIGHUP))
        );
        drop(h);
    }

    #[test]
    fn anonymous_ftp_of_the_image_can_write() {
        let conf = std::fs::read_to_string(Path::new(FIXTURES).join("etc/proftpd.conf")).unwrap();
        assert_eq!(anonymous_ftp_in(&conf), AnonymousFtp::Write);
        let fixed = deny_anonymous_write(&conf);
        assert_eq!(anonymous_ftp_in(&fixed), AnonymousFtp::ReadOnly);
        assert_eq!(fixed.lines().count(), conf.lines().count());
        // the server-wide <Limit WRITE> (for logged-in users) is kept
        assert_eq!(
            fixed.matches("AllowAll").count(),
            conf.matches("AllowAll").count() - 2
        );
        assert_eq!(deny_anonymous_write(&fixed), fixed);
        assert_eq!(anonymous_ftp_in("User root\n"), AnonymousFtp::Off);
        assert_eq!(
            anonymous_ftp_in("<Anonymous ~ftp>\n<Limit LOGIN>\nDenyAll\n</Limit>\n</Anonymous>\n"),
            AnonymousFtp::Off
        );
        assert_eq!(
            anonymous_ftp_in("#<Anonymous ~ftp>\n<Limit WRITE>\nAllowAll\n</Limit>\n"),
            AnonymousFtp::Off
        );
    }

    #[test]
    fn disabling_anonymous_write_reloads_proftpd() {
        let f = Fixture::new();
        let master = f.exec.add_process("proftpd", 1);
        let child = f.exec.add_process("proftpd", master);
        disable_anonymous_ftp_write(&f.host()).unwrap();
        assert_eq!(anonymous_ftp(&f.roots), Some(AnonymousFtp::ReadOnly));
        assert_eq!(*f.exec.signals.lock().unwrap(), [(master, libc::SIGHUP)]);
        let _ = child;
        assert_eq!(f.remounts(), 2);
        // saved for after a Linux update
        assert!(persist::load(&f.roots).unwrap().deny_anonymous_ftp_write);
        // nothing to do the second time
        disable_anonymous_ftp_write(&f.host()).unwrap();
        assert_eq!(f.remounts(), 2);
    }

    #[test]
    fn status_of_a_fresh_install() {
        let f = Fixture::new();
        let s = status(&f.roots);
        assert_eq!(s.root_password, PasswordCheck::Default);
        assert_eq!(s.samba_password, Some(PasswordCheck::Default));
        assert!(s.shared_host_keys());
        assert_eq!(s.anonymous_ftp, Some(AnonymousFtp::Write));
        assert_eq!(s.services.len(), 3);
    }
}
