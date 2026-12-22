//! The titles a radio stream carries (`SHOUTcast` / Icecast "ICY"
//! metadata): every `icy-metaint` bytes of audio, a length byte (in units
//! of 16 bytes) and as many bytes of text, `StreamTitle='...';`.

use std::io::{self, Read};
use std::sync::{Arc, Mutex, PoisonError};

use super::net::clean_text;

/// The largest distance between two titles taken (the usual one is 8 to
/// 32 KB).
const MAX_METAINT: usize = 16 * 1024 * 1024;

/// The last title read, taken by the thread that decodes the stream.
#[derive(Clone, Default)]
pub struct Titles(Arc<Mutex<Option<String>>>);

impl Titles {
    /// The title received since the last call.
    pub fn take(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub fn set(&self, title: String) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(title);
    }
}

/// A stream without its title blocks.
pub struct IcyReader<R> {
    inner: R,
    metaint: usize,
    /// Audio bytes before the next block.
    left: usize,
    titles: Titles,
}

impl<R: Read> IcyReader<R> {
    /// `None` for `metaint`: a stream without titles, passed as it is.
    pub fn new(inner: R, metaint: Option<usize>, titles: Titles) -> Self {
        let metaint = metaint.filter(|&m| m > 0 && m <= MAX_METAINT).unwrap_or(0);
        Self {
            inner,
            metaint,
            left: metaint,
            titles,
        }
    }

    fn read_block(&mut self) -> io::Result<()> {
        let mut len = [0u8; 1];
        self.inner.read_exact(&mut len)?;
        let len = usize::from(len[0]) * 16;
        if len > 0 {
            let mut block = [0u8; 255 * 16];
            self.inner.read_exact(&mut block[..len])?;
            if let Some(title) = stream_title(&block[..len]) {
                self.titles.set(title);
            }
        }
        self.left = self.metaint;
        Ok(())
    }
}

impl<R: Read> Read for IcyReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.metaint == 0 || buf.is_empty() {
            return self.inner.read(buf);
        }
        if self.left == 0 {
            self.read_block()?;
        }
        let n = buf.len().min(self.left);
        let n = self.inner.read(&mut buf[..n])?;
        self.left -= n;
        Ok(n)
    }
}

/// The title of a block; empty when the station says it has none.
fn stream_title(block: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"StreamTitle='";
    let start = block.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    let value = &block[start..];
    // the title may hold quotes: it ends at the first `';`
    let end = value
        .windows(2)
        .position(|w| w == b"';")
        .or_else(|| value.iter().position(|&c| c == 0))
        .unwrap_or(value.len());
    let value = &value[..end];
    let text = std::str::from_utf8(value).map_or_else(
        // the old servers' titles are in ISO-8859-1
        |_| value.iter().map(|&b| char::from(b)).collect(),
        str::to_owned,
    );
    Some(clean_text(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(text: &[u8]) -> Vec<u8> {
        let units = text.len().div_ceil(16);
        let mut out = vec![u8::try_from(units).unwrap()];
        out.extend_from_slice(text);
        out.resize(1 + units * 16, 0);
        out
    }

    #[test]
    fn titles_are_taken_out_of_the_audio() {
        let mut data = b"abcd".to_vec();
        data.extend(block(b"StreamTitle='It's - Me';StreamUrl='';"));
        data.extend(b"efgh");
        data.extend(block(b""));
        data.extend(b"ij");
        let titles = Titles::default();
        let mut out = Vec::new();
        IcyReader::new(&data[..], Some(4), titles.clone())
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, b"abcdefghij");
        assert_eq!(titles.take().as_deref(), Some("It's - Me"));
        assert_eq!(titles.take(), None);
    }

    #[test]
    fn without_an_interval_the_stream_is_untouched() {
        for metaint in [None, Some(0), Some(usize::MAX)] {
            let mut out = Vec::new();
            IcyReader::new(&b"\x01\x02\x03"[..], metaint, Titles::default())
                .read_to_end(&mut out)
                .unwrap();
            assert_eq!(out, [1, 2, 3]);
        }
    }

    #[test]
    fn hostile_titles() {
        // no terminator, ISO-8859-1, control characters, nothing
        assert_eq!(stream_title(b"StreamTitle='abc").as_deref(), Some("abc"));
        assert_eq!(
            stream_title(b"StreamTitle='\xe9t\xe9';").as_deref(),
            Some("été")
        );
        assert_eq!(
            stream_title("StreamTitle='a\u{1b}[31m\n\u{202e}b';".as_bytes()).as_deref(),
            Some("a [31m b")
        );
        assert_eq!(stream_title(b"StreamTitle='';").as_deref(), Some(""));
        assert_eq!(stream_title(b"StreamUrl='x';"), None);
        let long = format!("StreamTitle='{}';", "x".repeat(4000));
        assert_eq!(stream_title(long.as_bytes()).unwrap().len(), 200);
        // a block cut by the end of the stream is an error, not a panic
        let mut out = Vec::new();
        let cut = [b'a', 200, b'x'];
        assert!(
            IcyReader::new(&cut[..], Some(1), Titles::default())
                .read_to_end(&mut out)
                .is_err()
        );
    }
}
