use super::*;
#[cfg(feature = "music")]
use crate::core::audio::music::MusicStream;

/// Gives `data` a few bytes at a time, as a network does.
struct Drip(Vec<u8>, usize);

impl Read for Drip {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(700).min(self.0.len() - self.1);
        buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
        self.1 += n;
        Ok(n)
    }
}

fn input(data: &[u8]) -> Input {
    Input::new(Box::new(Drip(data.to_vec(), 0)))
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/audio/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn kinds() {
    let mp3 = [0xFF, 0xFB, 0x90, 0x00, 0, 0, 0, 0];
    let aac = [0xFF, 0xF1, 0x50, 0x80, 0x01, 0x7F, 0xFC, 0];
    for (head, mime, kind) in [
        (&b"OggS...."[..], "audio/mpeg", Kind::Ogg),
        (b"fLaC....", "", Kind::Flac),
        (b"\n#EXTM3U\n#EXT-X-VERSION:3", "audio/mpeg", Kind::Hls),
        (b"#EXTM3U\nhttp://x", "", Kind::Playlist),
        (b"[Playlist]\nFile1=http://x", "", Kind::Playlist),
        (b"\0\0\0\x20ftypM4A ", "audio/mp4", Kind::Other("MP4")),
        (b"<!DOCTYPE html>", "audio/mpeg", Kind::Other("a web page")),
        (&mp3, "", Kind::Mp3),
        (&aac, "", Kind::Aac),
        // joined in the middle of a frame: the type decides
        (b"\x12\x34\x56\x78", "audio/aacp; x=y", Kind::Aac),
        (b"\x12\x34\x56\x78", "Audio/MPEG", Kind::Mp3),
        (b"", "", Kind::Mp3),
    ] {
        assert_eq!(detect(head, mime), kind, "{head:?} {mime}");
    }
}

#[test]
fn playlists() {
    assert_eq!(
        playlist_url(b"[playlist]\r\nNumberOfEntries=1\r\nFile1=http://a/b\r\n").as_deref(),
        Some("http://a/b")
    );
    assert_eq!(
        playlist_url(b"#EXTM3U\n#EXTINF:1,x=y\nHTTPS://c?d=e\n").as_deref(),
        Some("HTTPS://c?d=e")
    );
    assert_eq!(
        playlist_url(b"File1=file:///etc/passwd\n/etc/passwd\n"),
        None
    );
}

#[cfg(feature = "music")]
fn decode(data: &[u8], mime: &str) -> std::result::Result<(Vec<i16>, Option<String>), StreamError> {
    let titles = Titles::default();
    let Opened::Audio(decoder, _) = open(input(data), mime, &titles)? else {
        panic!("moved");
    };
    let mut music = MusicStream::from_decoder(decoder).map_err(StreamError::Unsupported)?;
    let mut out = vec![0; 1 << 20];
    let n = music.fill(&mut out);
    out.truncate(n);
    Ok((out, titles.take()))
}

/// The local files' decoder gives the same samples.
#[cfg(feature = "music")]
fn from_file(name: &str) -> Vec<i16> {
    let path = format!("{}/tests/fixtures/audio/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut out = vec![0; 1 << 20];
    let n = MusicStream::open(&path).unwrap().fill(&mut out);
    out.truncate(n);
    out
}

#[test]
#[cfg(feature = "music")]
fn streams_decode_as_files_do() {
    for name in ["tone.mp3", "mono22.mp3", "tone.ogg", "tone.flac"] {
        let (stream, _) = decode(&fixture(name), "").unwrap();
        let file = from_file(name);
        assert!(!stream.is_empty(), "{name}");
        let common = stream.len().min(file.len());
        // the start of an MP3 may differ by a frame of silence
        assert!(
            common + 2 * 2 * 1152 * 2 >= stream.len().max(file.len()),
            "{name}: {} {}",
            stream.len(),
            file.len()
        );
    }
    assert_eq!(
        decode(&fixture("tone.flac"), "").unwrap().0,
        from_file("tone.flac")
    );
}

#[test]
#[cfg(feature = "music")]
fn a_stream_joined_on_the_way_and_chained_ones() {
    // the middle of a frame
    let mp3 = fixture("tone.mp3");
    let (part, _) = decode(&mp3[1000..], "audio/mpeg").unwrap();
    assert!(!part.is_empty());
    // a tag in front, a picture in it
    let mut tagged = b"ID3\x03\0\0\0\0\x4e\x20".to_vec();
    tagged.resize(10 + 10016, 0xFF);
    tagged.extend_from_slice(&mp3);
    assert_eq!(
        decode(&tagged, "").unwrap().0.len(),
        decode(&mp3, "").unwrap().0.len()
    );
    // the next song of an Ogg radio
    let ogg = fixture("tone.ogg");
    let one = decode(&ogg, "").unwrap().0.len();
    let two = decode(&[ogg.clone(), ogg].concat(), "").unwrap().0.len();
    assert!(two > one * 19 / 10, "{one} {two}");
}

#[test]
#[cfg(feature = "ffmpeg")]
fn aac_and_opus() {
    #[cfg(feature = "music")]
    {
        let (aac, _) = decode(&fixture("tone.aac")[100..], "audio/aac").unwrap();
        assert!((80_000..100_000).contains(&aac.len()), "{}", aac.len());
        assert!(aac.iter().any(|s| s.unsigned_abs() > 1000));
        let (opus, title) = decode(&fixture("tone.opus"), "").unwrap();
        assert!((80_000..100_000).contains(&opus.len()), "{}", opus.len());
        assert!(opus.iter().any(|s| s.unsigned_abs() > 1000));
        assert_eq!(title.as_deref(), Some("Tester - Tone"));
    }
    // comments whose lengths lie
    assert!(ff::opus_tags(b"OpusTags\xff\xff\xff\xffabc").is_empty());
    assert!(ff::opus_tags(b"OpusTags\0\0\0\0\xff\xff\xff\xff\x05\0\0\0ab").is_empty());
}

#[test]
fn malformed_streams_end() {
    let titles = Titles::default();
    let mut seed = 0x1234_5678u32;
    let mut noise = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed.to_le_bytes()[0]
            })
            .collect()
    };
    let mut cases = vec![
        Vec::new(),
        noise(600_000),
        b"OggS".to_vec(),
        b"fLaC".to_vec(),
    ];
    for name in ["tone.mp3", "tone.ogg", "tone.flac", "tone.aac", "tone.opus"] {
        let good = fixture(name);
        cases.push(good[..good.len() / 2].to_vec());
        let mut broken = good.clone();
        for i in (200..broken.len()).step_by(97) {
            broken[i] = broken[i].wrapping_add(31);
        }
        cases.push(broken);
        cases.push([&good[..good.len().min(300)], &noise(400_000)].concat());
    }
    for (i, case) in cases.iter().enumerate() {
        for mime in ["", "audio/aac"] {
            if let Ok(Opened::Audio(mut decoder, _)) = open(input(case), mime, &titles) {
                let mut out = Vec::new();
                let mut packets = 0;
                while let Ok(true) = decoder.decode(&mut out) {
                    out.clear();
                    packets += 1;
                    assert!(packets < 100_000, "case {i}");
                }
            }
        }
    }
}
