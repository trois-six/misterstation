//! The SubRip subtitles of the screensaver (new code): ES hands the file
//! `writeSubtitle` writes to libVLC (`--sub-file`), which draws it over the
//! video. The FFmpeg player parses the same file and draws the cues itself.
//!
//! Only what `writeSubtitle` produces needs to be understood (numbered
//! cues, `H:M:S,ms --> H:M:S,ms` timings whose seconds may exceed 59, text
//! lines, `<i>` italics), but any well-formed SubRip file is read.

/// One line of a cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueLine {
    pub text: String,
    pub italic: bool,
}

/// A subtitle shown from `start_ms` (inclusive) to `end_ms` (exclusive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub lines: Vec<CueLine>,
}

/// `H:M:S,ms` (fields are not range checked, like VLC's `sscanf`).
fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (hms, ms) = s.split_once([',', '.'])?;
    let mut it = hms.split(':');
    let h: i64 = it.next()?.trim().parse().ok()?;
    let m: i64 = it.next()?.trim().parse().ok()?;
    let sec: i64 = it.next()?.trim().parse().ok()?;
    let ms: i64 = ms.trim().parse().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

fn parse_line(line: &str) -> CueLine {
    let italic = line.contains("<i>");
    let text = line.replace("<i>", "").replace("</i>", "");
    CueLine { text, italic }
}

/// Parses a SubRip file.
pub fn parse_srt(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r')).peekable();
    while lines.peek().is_some() {
        // skip blank lines and the cue number
        let Some(line) = lines.next() else { break };
        let timing = if line.contains("-->") {
            line
        } else if line.trim().is_empty() {
            continue;
        } else {
            match lines.next() {
                Some(l) if l.contains("-->") => l,
                _ => continue,
            }
        };
        let Some((a, b)) = timing.split_once("-->") else {
            continue;
        };
        let (Some(start_ms), Some(end_ms)) = (parse_time(a), parse_time(b)) else {
            continue;
        };
        let mut cue = Cue {
            start_ms,
            end_ms,
            lines: Vec::new(),
        };
        while let Some(l) = lines.peek() {
            if l.trim().is_empty() {
                break;
            }
            cue.lines.push(parse_line(l));
            lines.next();
        }
        cues.push(cue);
    }
    cues
}

/// The cue to show at `t_ms`, if any.
pub fn active(cues: &[Cue], t_ms: i64) -> Option<&Cue> {
    cues.iter().find(|c| c.start_ms <= t_ms && t_ms < c.end_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_write_subtitle_output() {
        let srt = "1\n00:00:01,000 --> 00:00:08,000\nGame\n<i>System</i>\n\n\
                   2\n00:00:26,000 --> 00:00:30,000\nGame\n<i>System</i>\n";
        let cues = parse_srt(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 8000));
        assert_eq!(
            cues[0].lines,
            vec![
                CueLine {
                    text: "Game".into(),
                    italic: false
                },
                CueLine {
                    text: "System".into(),
                    italic: true
                }
            ]
        );
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (26000, 30000));
        assert!(active(&cues, 999).is_none());
        assert_eq!(active(&cues, 1000), Some(&cues[0]));
        assert!(active(&cues, 8000).is_none());
        assert_eq!(active(&cues, 29_999), Some(&cues[1]));
    }

    #[test]
    fn seconds_above_59_and_crlf() {
        let cues = parse_srt("1\r\n00:00:01,000 --> 00:00:120,000\r\nA\r\n");
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 120_000));
        assert_eq!(cues[0].lines[0].text, "A");
        assert!(parse_srt("garbage\n\n").is_empty());
    }
}
