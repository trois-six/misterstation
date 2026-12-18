//! Which console a disc is for, offline, from what the disc itself says
//! (MiSTer's physical discs, `app::mister::system::disc`): the same
//! headers and boot files the RetroAchievements rules above read, plus
//! the serial and the title some of them carry, then the disc's
//! RetroAchievements hash (which game lists may hold as `cheevosHash`).
//!
//! | Console | Seen from |
//! |---|---|
//! | Mega CD | `SEGADISCSYSTEM` in sector 0; serial at 0x180, title at 0x150 (else 0x120) |
//! | Saturn | `SEGA SEGASATURN` in sector 0; serial at 0x20, title at 0x60 |
//! | 3DO | the Opera volume header in sector 0; label at 0x28 |
//! | PC-FX | `PC-FX:Hu_CD-ROM` at the start of the largest data track, or of track 2 |
//! | PC Engine CD | `PC Engine CD-ROM SYSTEM` in the second sector of the first data track; title at 106 |
//! | PlayStation | `BOOT` in `SYSTEM.CNF` (serial from the boot file's name), or `PSX.EXE` on a `PLAYSTATION` volume; `BOOT2` (PlayStation 2) is not |
//! | Neo Geo CD | `IPL.TXT` in the ISO 9660 file system; the volume name |
//! | CD-i | the `CD-I ` disc label in sector 16; the volume name |
//!
//! Audio discs and anything else are not identified (`None`).

use super::{
    Disc, FIRST_DATA, LARGEST, Track, TrackSet, find_file_sector, find_playstation_executable,
};
use crate::app::hasher::cheevos::console::{
    CDI, NEO_GEO_CD, PC_ENGINE_CD, PCFX, PLAYSTATION, SATURN, SEGA_CD, THREEDO,
};
use crate::app::hasher::cheevos::disc_hash;

/// What a disc is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscId {
    /// The RetroAchievements console id (`console::PLAYSTATION`...).
    pub console: u16,
    /// The product number the disc carries (`SLUS-00594`, `T-12705H`,
    /// `GM MK-4407 -00`), when it has one.
    pub serial: Option<String>,
    /// The title or volume name the disc carries, when it has one.
    pub label: Option<String>,
    /// Its RetroAchievements hash, for the consoles with a rule.
    pub hash: Option<String>,
}

/// Identifies the disc `set` reads (see the module docs).
pub(crate) fn identify(set: &mut dyn TrackSet) -> Option<DiscId> {
    let (console, serial, label) = {
        let mut disc = Disc::Tracks(&mut *set);
        detect(&mut disc)?
    };
    let hash = disc_hash(console, &mut Disc::Tracks(set));
    Some(DiscId {
        console,
        serial,
        label,
        hash,
    })
}

type Found = (u16, Option<String>, Option<String>);

fn detect(disc: &mut Disc<'_>) -> Option<Found> {
    if let Some(found) = first_sector(disc) {
        return Some(found);
    }
    if let Some(found) = pc_engine(disc) {
        return Some(found);
    }
    let mut track = disc.open_track(1)?;
    iso_volume(&mut track)
}

/// The Sega and 3DO headers in the first sector of track 1.
fn first_sector(disc: &mut Disc<'_>) -> Option<Found> {
    const OPERAFS_IDENTIFIER: [u8; 7] = [0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01];
    let mut head = [0u8; 0x200];
    {
        let mut track = disc.open_track(1)?;
        let first = track.first_track_sector();
        if track.read_sector(first, &mut head) < head.len() {
            return None;
        }
    }
    if &head[..16] == b"SEGADISCSYSTEM  " {
        let label = text(&head[0x150..0x180]).or_else(|| text(&head[0x120..0x150]));
        return Some((SEGA_CD, text(&head[0x180..0x18E]), label));
    }
    if &head[..16] == b"SEGA SEGASATURN " {
        return Some((SATURN, text(&head[0x20..0x2A]), text(&head[0x60..0xD0])));
    }
    if head[..7] == OPERAFS_IDENTIFIER {
        return Some((THREEDO, None, text(&head[0x28..0x48])));
    }
    None
}

/// The NEC consoles: the PC-FX boot header, then the PC Engine CD's.
fn pc_engine(disc: &mut Disc<'_>) -> Option<Found> {
    const PCFX_MARKER: &[u8] = b"PC-FX:Hu_CD-ROM";
    let mut buffer = [0u8; 128];
    for track in [LARGEST, 2] {
        if let Some(mut t) = disc.open_track(track) {
            let first = t.first_track_sector();
            if t.read_sector(first, &mut buffer[..32]) == 32 && &buffer[..15] == PCFX_MARKER {
                return Some((PCFX, None, None));
            }
        }
    }
    let mut track = disc.open_track(FIRST_DATA)?;
    let first = track.first_track_sector();
    if track.read_sector(first + 1, &mut buffer) == buffer.len()
        && &buffer[32..55] == b"PC Engine CD-ROM SYSTEM"
    {
        return Some((PC_ENGINE_CD, None, text(&buffer[106..128])));
    }
    None
}

/// The consoles of ISO 9660 (and CD-i) volumes.
fn iso_volume(track: &mut Track<'_>) -> Option<Found> {
    let mut volume = [0u8; 2048];
    let first = track.first_track_sector();
    if track.read_sector(first + 16, &mut volume) < 72 {
        return None;
    }
    let name = text(&volume[40..72]);
    if &volume[1..6] == b"CD-I " {
        return Some((CDI, None, name));
    }
    // a mode 2 track without the `CD001` marker is read with its 8-byte
    // subheader (`determine_sector_size`): the CD-i disc label after it
    if &volume[9..14] == b"CD-I " {
        return Some((CDI, None, text(&volume[48..80])));
    }
    if &volume[1..6] != b"CD001" {
        return None;
    }
    // a PlayStation 2 disc boots `BOOT2`, which `BOOT` does not match
    if find_playstation_executable(track, "BOOT2", "cdrom0:").is_some() {
        return None;
    }
    if let Some((boot, _, _)) = find_playstation_executable(track, "BOOT", "cdrom:") {
        return Some((PLAYSTATION, playstation_serial(&boot), name));
    }
    if volume[8..40].starts_with(b"PLAYSTATION") && find_file_sector(track, "PSX.EXE").is_some() {
        return Some((PLAYSTATION, None, name));
    }
    if find_file_sector(track, "IPL.TXT").is_some() {
        return Some((NEO_GEO_CD, None, name));
    }
    None
}

/// The serial a PlayStation boot file is named after (`SLUS_005.94` →
/// `SLUS-00594`), `None` for another name (`MAIN.EXE`).
pub(crate) fn playstation_serial(boot: &str) -> Option<String> {
    let name = boot.rsplit(['\\', '/']).next().unwrap_or(boot);
    let b = name.as_bytes();
    let ok = b.len() == 11
        && b[..4].iter().all(u8::is_ascii_alphabetic)
        && matches!(b[4], b'_' | b'-')
        && b[5..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'.'
        && b[9..].iter().all(u8::is_ascii_digit);
    ok.then(|| {
        format!(
            "{}-{}{}",
            name[..4].to_ascii_uppercase(),
            &name[5..8],
            &name[9..]
        )
    })
}

/// Printable ASCII of a header field, spaces collapsed; `None` when blank.
pub(crate) fn text(field: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(field.len());
    for &b in field {
        let c = if (0x20..0x7F).contains(&b) {
            char::from(b)
        } else {
            ' '
        };
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_of_playstation_boot_files() {
        assert_eq!(
            playstation_serial("SLUS_005.94").as_deref(),
            Some("SLUS-00594")
        );
        assert_eq!(
            playstation_serial("scps-100.01").as_deref(),
            Some("SCPS-10001")
        );
        assert_eq!(
            playstation_serial("EXE\\SLES_012.34").as_deref(),
            Some("SLES-01234")
        );
        assert_eq!(playstation_serial("MAIN.EXE"), None);
        assert_eq!(playstation_serial("SLUS_0059.4"), None);
    }

    #[test]
    fn header_text() {
        assert_eq!(text(b"  GM MK-4407 -00").as_deref(), Some("GM MK-4407 -00"));
        assert_eq!(text(b"A\0\0B   C  ").as_deref(), Some("A B C"));
        assert_eq!(text(b"   \0\xff"), None);
    }
}
