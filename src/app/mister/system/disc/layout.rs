//! A disc's table of contents laid out as image files: a cue sheet and
//! one raw `.bin` per track, Redump's layout (the one every MiSTer CD
//! core is tested with), which the FUSE server serves and COPY TO
//! LIBRARY writes.
//!
//! The table of contents gives each track's `INDEX 01` only. A track's
//! file runs from its first sector to the next track's file, so every
//! sector of the disc is in exactly one file at the place a cue sheet
//! reader computes for it. Before every track but the first a disc has
//! a pregap, which Redump stores at the start of that track's file
//! (`INDEX 00 00:00:00`, `INDEX 01 00:02:00`): two seconds (150 sectors)
//! where the mode changes (data after audio, audio after data: the
//! standard's minimum) and, on most discs, between audio tracks too (the
//! mastering tools' default). Only the subchannel tells the real one, so
//! the layout stores two seconds before every track: the files are
//! Redump's on those discs (checked against a Redump dump with 32 audio
//! tracks), and elsewhere the sectors are at the same places with the
//! same `INDEX 01` (a longer pregap ends the previous file, a gapless
//! track's file starts with the previous track's last two seconds).

use std::fmt::Write as _;

use crate::app::hasher::cheevos::{FIRST_DATA, FIRST_OF_SECOND_SESSION, LARGEST, LAST};
use crate::core::sys::cdrom::RAW_SECTOR;

/// A raw sector's bytes.
pub const SECTOR_BYTES: u64 = RAW_SECTOR as u64;

/// The pregap stored before every track but the first (two seconds).
pub const PREGAP: u32 = 150;

/// The longest file stem the cue sheet names (Main's cue readers read
/// lines of 128 bytes: `FILE "<stem> (Track 99).bin" BINARY`).
pub const MAX_STEM: usize = 80;

/// A track's sectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMode {
    Audio,
    Mode1,
    Mode2,
}

impl TrackMode {
    /// Its cue sheet type.
    #[must_use]
    pub fn cue(self) -> &'static str {
        match self {
            Self::Audio => "AUDIO",
            Self::Mode1 => "MODE1/2352",
            Self::Mode2 => "MODE2/2352",
        }
    }

    #[must_use]
    pub fn is_data(self) -> bool {
        self != Self::Audio
    }
}

/// A track and its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub number: u8,
    pub mode: TrackMode,
    /// Its `INDEX 01` (the table of contents' address).
    pub start: u32,
    /// The first sector of its file (`start` minus the pregap stored).
    pub file_start: u32,
    /// One past the last sector of its file.
    pub file_end: u32,
}

impl Track {
    /// The pregap sectors stored at the start of its file.
    #[must_use]
    pub fn pregap(&self) -> u32 {
        self.start - self.file_start
    }

    #[must_use]
    pub fn sectors(&self) -> u32 {
        self.file_end - self.file_start
    }

    /// Its file's size in bytes.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        u64::from(self.sectors()) * SECTOR_BYTES
    }
}

/// A disc's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub tracks: Vec<Track>,
    /// The lead-out's address: one past the disc's last sector.
    pub leadout: u32,
}

impl Layout {
    /// The layout of a table of contents (`(number, INDEX 01, mode)` per
    /// track, in order); `None` when it is not one (no track, numbers or
    /// addresses out of order, a track past the lead-out).
    #[must_use]
    pub fn new(toc: &[(u8, u32, TrackMode)], leadout: u32) -> Option<Self> {
        if toc.is_empty() {
            return None;
        }
        for (i, &(number, start, _)) in toc.iter().enumerate() {
            let next = toc.get(i + 1).map_or(leadout, |t| t.1);
            if number == 0 || start >= next || toc.get(i + 1).is_some_and(|t| t.0 != number + 1) {
                return None;
            }
        }
        let mut tracks: Vec<Track> = Vec::with_capacity(toc.len());
        for &(number, start, mode) in toc {
            let mut file_start = start;
            if let Some(prev) = tracks.last_mut() {
                // (the previous file keeps at least one sector)
                if start - prev.file_start > PREGAP {
                    file_start = start - PREGAP;
                }
                prev.file_end = file_start;
            }
            tracks.push(Track {
                number,
                mode,
                start,
                file_start,
                file_end: leadout,
            });
        }
        Some(Self { tracks, leadout })
    }

    /// A number that changes with the disc (its tracks, their modes and
    /// the lead-out): FNV-1a.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |v: u32| {
            for b in v.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for t in &self.tracks {
            eat(u32::from(t.number));
            eat(t.start);
            eat(t.mode as u32);
        }
        eat(self.leadout);
        h
    }

    /// The bytes of every track file.
    pub fn total_bytes(&self) -> u64 {
        self.tracks.iter().map(Track::bytes).sum()
    }

    /// Track `index`'s file name (Redump's: `<stem>.bin` for a single
    /// track, else `<stem> (Track N).bin`, two digits from ten tracks).
    #[must_use]
    pub fn file_name(&self, stem: &str, index: usize) -> String {
        if self.tracks.len() == 1 {
            return format!("{stem}.bin");
        }
        let number = self.tracks[index].number;
        if self.tracks.len() >= 10 {
            format!("{stem} (Track {number:02}).bin")
        } else {
            format!("{stem} (Track {number}).bin")
        }
    }

    /// The cue sheet naming the files of [`Self::file_name`].
    #[must_use]
    pub fn cue_sheet(&self, stem: &str) -> String {
        let mut cue = String::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let _ = write!(
                cue,
                "FILE \"{}\" BINARY\r\n  TRACK {:02} {}\r\n",
                self.file_name(stem, i),
                t.number,
                t.mode.cue()
            );
            if t.pregap() > 0 {
                let _ = write!(
                    cue,
                    "    INDEX 00 00:00:00\r\n    INDEX 01 {}\r\n",
                    msf(t.pregap())
                );
            } else {
                cue.push_str("    INDEX 01 00:00:00\r\n");
            }
        }
        cue
    }

    /// The track holding disc sector `lba` in its file.
    #[cfg(test)]
    #[must_use]
    pub fn track_of(&self, lba: u32) -> Option<&Track> {
        self.tracks
            .iter()
            .find(|t| (t.file_start..t.file_end).contains(&lba))
    }

    /// Whether `lba` is in a transition a drive may not read back: the
    /// last sectors before a track whose mode differs from the previous
    /// one's (its pregap, and the two run-out sectors of a data track
    /// before it). Read errors there are read as silence.
    #[must_use]
    pub fn in_transition(&self, lba: u32) -> bool {
        self.tracks.windows(2).any(|w| {
            w[0].mode.is_data() != w[1].mode.is_data()
                && (w[1].start.saturating_sub(PREGAP + 2)..w[1].start).contains(&lba)
        })
    }

    /// The index of the track a hash rule's selector names (rcheevos'
    /// rules for a disc without sessions: CHD images'), or `None`.
    #[must_use]
    pub fn select(&self, selector: u32) -> Option<usize> {
        match selector {
            FIRST_DATA => self.tracks.iter().position(|t| t.mode.is_data()),
            LAST => self.tracks.len().checked_sub(1),
            LARGEST => {
                // the first of the largest data tracks
                let mut largest: Option<usize> = None;
                for (i, t) in self.tracks.iter().enumerate() {
                    if t.mode.is_data()
                        && largest.is_none_or(|l| t.sectors() > self.tracks[l].sectors())
                    {
                        largest = Some(i);
                    }
                }
                largest
            }
            FIRST_OF_SECOND_SESSION => None,
            n => self.tracks.iter().position(|t| u32::from(t.number) == n),
        }
    }
}

/// `MM:SS:FF` of a sector count.
fn msf(sectors: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        sectors / (75 * 60),
        (sectors / 75) % 60,
        sectors % 75
    )
}

/// A file name of a disc: what `name` says, with the characters exFAT and
/// Main's cue readers refuse replaced (`"*/:<>?\|`, control characters),
/// no leading or trailing dot or space, at most [`MAX_STEM`] bytes.
#[must_use]
pub fn file_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let c = if c.is_control() || "\"*/:<>?\\|".contains(c) {
            '_'
        } else {
            c
        };
        if out.len() + c.len_utf8() > MAX_STEM {
            break;
        }
        out.push(c);
    }
    let trimmed = out.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "Disc".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::TrackMode::{Audio, Mode1, Mode2};
    use super::*;

    #[test]
    fn a_single_data_track() {
        let l = Layout::new(&[(1, 0, Mode2)], 300_000).unwrap();
        assert_eq!(l.tracks[0].file_start, 0);
        assert_eq!(l.tracks[0].file_end, 300_000);
        assert_eq!(l.total_bytes(), 300_000 * 2352);
        assert_eq!(l.file_name("SLUS-00594", 0), "SLUS-00594.bin");
        assert_eq!(
            l.cue_sheet("SLUS-00594"),
            "FILE \"SLUS-00594.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n"
        );
        assert_eq!(l.track_of(299_999).unwrap().number, 1);
        assert!(l.track_of(300_000).is_none());
        assert!(!l.in_transition(299_999));
    }

    #[test]
    fn pregaps_are_stored_with_their_track() {
        // data, audio, audio, data (a PC Engine CD starts with audio)
        let l = Layout::new(
            &[
                (1, 0, Mode1),
                (2, 10_000, Audio),
                (3, 12_000, Audio),
                (4, 20_000, Mode1),
            ],
            30_000,
        )
        .unwrap();
        let files: Vec<(u32, u32)> = l
            .tracks
            .iter()
            .map(|t| (t.file_start, t.file_end))
            .collect();
        assert_eq!(
            files,
            [
                (0, 9_850),
                (9_850, 11_850),
                (11_850, 19_850),
                (19_850, 30_000)
            ]
        );
        assert_eq!(l.tracks[1].pregap(), 150);
        assert_eq!(l.tracks[2].pregap(), 150);
        let cue = l.cue_sheet("Game");
        assert!(cue.contains(
            "FILE \"Game (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n"
        ));
        assert!(cue.contains(
            "FILE \"Game (Track 3).bin\" BINARY\r\n  TRACK 03 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n"
        ));
        assert!(cue.contains("  TRACK 04 MODE1/2352\r\n    INDEX 00 00:00:00\r\n"));
        // every sector in one file, in order
        assert_eq!(l.total_bytes(), 30_000 * 2352);
        assert_eq!(l.track_of(9_849).unwrap().number, 1);
        assert_eq!(l.track_of(9_850).unwrap().number, 2);
        assert!(l.in_transition(9_848));
        assert!(l.in_transition(9_999));
        assert!(!l.in_transition(10_000));
        // between two audio tracks: no transition
        assert!(!l.in_transition(11_999));
        // a track shorter than the pregap keeps its sectors
        let l = Layout::new(&[(1, 0, Mode1), (2, 100, Audio), (3, 200, Audio)], 1000).unwrap();
        let files: Vec<(u32, u32)> = l
            .tracks
            .iter()
            .map(|t| (t.file_start, t.file_end))
            .collect();
        assert_eq!(files, [(0, 100), (100, 200), (200, 1000)]);
        assert_eq!(l.cue_sheet("G").matches("INDEX 00").count(), 0);
        assert!(!l.in_transition(9_847));
    }

    #[test]
    fn ten_tracks_get_two_digits() {
        let toc: Vec<(u8, u32, TrackMode)> = (1..=10)
            .map(|n| {
                (
                    n,
                    u32::from(n - 1) * 1000,
                    if n == 1 { Mode1 } else { Audio },
                )
            })
            .collect();
        let l = Layout::new(&toc, 10_000).unwrap();
        assert_eq!(l.file_name("G", 0), "G (Track 01).bin");
        assert_eq!(l.file_name("G", 9), "G (Track 10).bin");
        // the longest line Main reads: 128 bytes
        let stem = "x".repeat(MAX_STEM);
        let cue = l.cue_sheet(&stem);
        assert!(cue.lines().all(|line| line.len() < 128), "{cue}");
    }

    #[test]
    fn selectors_follow_the_hash_rules() {
        let l = Layout::new(
            &[
                (1, 0, Audio),
                (2, 100, Mode1),
                (3, 400, Mode1),
                (4, 900, Audio),
            ],
            1000,
        )
        .unwrap();
        assert_eq!(l.select(FIRST_DATA), Some(1));
        assert_eq!(l.select(LAST), Some(3));
        assert_eq!(l.select(LARGEST), Some(2));
        assert_eq!(l.select(FIRST_OF_SECOND_SESSION), None);
        assert_eq!(l.select(2), Some(1));
        assert_eq!(l.select(5), None);
    }

    #[test]
    fn bad_tables_of_contents() {
        assert!(Layout::new(&[], 100).is_none());
        assert!(Layout::new(&[(1, 0, Mode1), (3, 50, Audio)], 100).is_none());
        assert!(Layout::new(&[(1, 0, Mode1), (2, 0, Audio)], 100).is_none());
        assert!(Layout::new(&[(1, 0, Mode1)], 0).is_none());
        assert!(Layout::new(&[(0, 0, Mode1)], 10).is_none());
    }

    #[test]
    fn fingerprints_differ_by_disc() {
        let a = Layout::new(&[(1, 0, Mode2)], 1000).unwrap();
        let b = Layout::new(&[(1, 0, Mode2)], 1001).unwrap();
        let c = Layout::new(&[(1, 0, Mode1)], 1000).unwrap();
        assert_ne!(a.fingerprint(), b.fingerprint());
        assert_ne!(a.fingerprint(), c.fingerprint());
        assert_eq!(a.fingerprint(), a.clone().fingerprint());
    }

    #[test]
    fn file_stems() {
        assert_eq!(
            file_stem("Final Fantasy VII: Disc 1"),
            "Final Fantasy VII_ Disc 1"
        );
        assert_eq!(file_stem(" ..a/b?. "), "a_b_");
        assert_eq!(file_stem("..."), "Disc");
        assert_eq!(file_stem(&"é".repeat(100)).len(), MAX_STEM);
    }
}
