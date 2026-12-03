//! The colours of a sprite's source in the menu core's sprite formats
//! (MiSTerStation, not in ES; ABI 1.6): 256 premultiplied palette entries
//! (`FMT` 7), or ARGB4444 (`FMT` 5) when 256 colours do not do.
//!
//! * **Exact** when the source has at most 255 colours besides
//!   transparent black (a flat logo, a text): the palette holds them all,
//!   the source is shown as drawn.
//! * **Median cut** otherwise: the boxes of colours (premultiplied A, R,
//!   G, B) are split at the median of their widest channel, the box with
//!   the largest spread first, until 255 boxes; each takes the mean of its
//!   colours (a mean of premultiplied colours is premultiplied: no colour
//!   above its alpha). Each pixel takes its box's entry (no search of the
//!   nearest entry: one pass, the A9's time).
//! * **Or ARGB4444**: its error is measured too (the straight colour
//!   rounded to 4 bits, as the core decodes it, `v << 4 | v`, against
//!   the premultiplied pixel), and the format with the smaller squared
//!   error is kept. ARGB4444's transparent pixels take the colour of an
//!   opaque neighbour: the core's bilinear sampling interpolates a
//!   straight colour, which would otherwise darken the edges.
//!
//! Transparent black is entry 0 of every palette, and stays exact in both
//! formats. A source drawn over a flat colour (a carousel's band under
//! its logos, see `super`) has that colour as its entry 0 instead
//! ([`quantize_over`]): exact whatever the rest, so that the band the
//! sprite shows around the logo is the band the frame shows around it; such
//! a source is always palettized (ARGB4444 would round the band). Memory:
//! the indices or the 16-bit pixels, and a pixel list of 4 bytes a pixel
//! while the palette is made (freed with it).

/// A source's pixels in one of the core's sprite formats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quantized {
    /// An index a pixel into `palette`: premultiplied `0xAARRGGBB`
    /// entries, entry 0 transparent black.
    Pal8 {
        indices: Vec<u8>,
        palette: Box<[u32; 256]>,
    },
    /// Straight-alpha `AAAARRRRGGGGBBBB` a pixel.
    Argb4444(Vec<u16>),
}

/// The channel `c` (0 blue, 1 green, 2 red, 3 alpha) of `0xAARRGGBB`.
#[inline]
fn ch(p: u32, c: usize) -> u32 {
    (p >> (8 * c)) & 0xFF
}

/// The pixels `px` (`w` x `h`, premultiplied `0xAARRGGBB`) drawn over the
/// flat colour `bg` (premultiplied `0xAARRGGBB`; 0: transparent black, a
/// source drawn alone) in the format that keeps them best (see the module
/// docs): `bg` is entry 0, exact, and the pixels are palettized unless
/// `bg` is transparent black.
#[must_use]
pub fn quantize_over(px: &[u32], w: usize, h: usize, bg: u32) -> Quantized {
    debug_assert_eq!(px.len(), w * h);
    if let Some(exact) = exact(px, bg) {
        return exact;
    }
    let (indices, palette, pal_err) = median_cut(px, bg);
    if bg != 0 || pal_err <= argb4444_error(px) {
        Quantized::Pal8 { indices, palette }
    } else {
        Quantized::Argb4444(argb4444(px, w, h))
    }
}

/// The palette of a source of at most 255 colours besides `bg` (entry 0),
/// with the indices: `None` with more.
fn exact(px: &[u32], bg: u32) -> Option<Quantized> {
    // an open-addressed table of the colours, each XORed with `bg` (0
    // marks a free slot: `bg` is entry 0 anyway)
    const SLOTS: usize = 1024;
    let mut keys = [0u32; SLOTS];
    let mut vals = [0u8; SLOTS];
    let mut palette = Box::new([0u32; 256]);
    palette[0] = bg;
    let mut n = 1usize;
    let mut indices = vec![0u8; px.len()];
    for (out, &p) in indices.iter_mut().zip(px) {
        let key = p ^ bg;
        if key == 0 {
            continue;
        }
        let mut slot = (key.wrapping_mul(0x9E37_79B9) >> 22) as usize;
        loop {
            if keys[slot] == key {
                *out = vals[slot];
                break;
            }
            if keys[slot] == 0 {
                if n == 256 {
                    return None;
                }
                keys[slot] = key;
                // (n is at most 255 here)
                let index = u8::try_from(n).unwrap_or(0);
                vals[slot] = index;
                palette[n] = p;
                *out = index;
                n += 1;
                break;
            }
            slot = (slot + 1) % SLOTS;
        }
    }
    Some(Quantized::Pal8 { indices, palette })
}

/// A box of colours: its pixels (a range of the pixel list), each
/// channel's lowest and highest value.
#[derive(Clone, Copy)]
struct Bin {
    start: usize,
    end: usize,
    lo: [u32; 4],
    hi: [u32; 4],
}

impl Bin {
    fn new(px: &[u32], list: &[u32], start: usize, end: usize) -> Self {
        let mut lo = [255; 4];
        let mut hi = [0; 4];
        for &i in &list[start..end] {
            let p = px[i as usize];
            for c in 0..4 {
                lo[c] = lo[c].min(ch(p, c));
                hi[c] = hi[c].max(ch(p, c));
            }
        }
        Self { start, end, lo, hi }
    }

    /// The widest channel and its spread.
    fn widest(&self) -> (usize, u32) {
        (0..4)
            .map(|c| (c, self.hi[c] - self.lo[c]))
            .max_by_key(|&(_, r)| r)
            .unwrap_or((0, 0))
    }

    /// What splitting it would gain, roughly: its spread squared times its
    /// pixels.
    fn score(&self) -> u64 {
        let (_, r) = self.widest();
        u64::from(r) * u64::from(r) * (self.end - self.start) as u64
    }
}

/// The median cut (see the module docs) of the pixels other than `bg`
/// (entry 0): the indices, the palette, and the squared error summed over
/// the pixels and their four channels.
fn median_cut(px: &[u32], bg: u32) -> (Vec<u8>, Box<[u32; 256]>, u64) {
    let mut list: Vec<u32> = (0..u32::try_from(px.len()).unwrap_or(u32::MAX))
        .filter(|&i| px[i as usize] != bg)
        .collect();
    let mut bins = Vec::with_capacity(255);
    if !list.is_empty() {
        bins.push(Bin::new(px, &list, 0, list.len()));
    }
    while bins.len() < 255 {
        let Some((k, _)) = bins
            .iter()
            .enumerate()
            .filter(|(_, b)| b.end - b.start > 1 && b.widest().1 > 0)
            .max_by_key(|(_, b)| b.score())
        else {
            break;
        };
        let b = bins[k];
        let (c, _) = b.widest();
        let mid = (b.end - b.start) / 2;
        list[b.start..b.end].select_nth_unstable_by_key(mid, |&i| ch(px[i as usize], c));
        let mid = b.start + mid;
        bins[k] = Bin::new(px, &list, b.start, mid);
        bins.push(Bin::new(px, &list, mid, b.end));
    }
    let mut palette = Box::new([0u32; 256]);
    palette[0] = bg;
    let mut indices = vec![0u8; px.len()];
    let mut err = 0u64;
    for (k, b) in bins.iter().enumerate() {
        let n = (b.end - b.start) as u64;
        let mut sum = [0u64; 4];
        for &i in &list[b.start..b.end] {
            let p = px[i as usize];
            for (c, s) in sum.iter_mut().enumerate() {
                *s += u64::from(ch(p, c));
            }
        }
        let mean = sum.map(|s| u32::try_from((s + n / 2) / n).unwrap_or(255));
        let entry = mean[3] << 24 | mean[2] << 16 | mean[1] << 8 | mean[0];
        palette[k + 1] = entry;
        for &i in &list[b.start..b.end] {
            let p = px[i as usize];
            indices[i as usize] = u8::try_from(k + 1).unwrap_or(0);
            for (c, &m) in mean.iter().enumerate() {
                let d = i64::from(ch(p, c)) - i64::from(m);
                err += d.unsigned_abs().pow(2);
            }
        }
    }
    (indices, palette, err)
}

/// A premultiplied pixel in ARGB4444: its alpha rounded to 4 bits, its
/// straight colour too (`(4-bit alpha, 4-bit red, green, blue)`).
fn to_4444(p: u32) -> [u32; 4] {
    let a = ch(p, 3);
    let four = |v: u32| (v * 15 + 127) / 255;
    if a == 0 {
        return [0; 4];
    }
    let straight = |c: usize| (ch(p, c) * 255 + a / 2) / a;
    [
        four(a),
        four(straight(2).min(255)),
        four(straight(1).min(255)),
        four(straight(0).min(255)),
    ]
}

/// The squared error of [`argb4444`], against the premultiplied pixels:
/// the 4-bit values decoded as the core decodes them (`v * 17`), the
/// colour then weighed by the decoded alpha.
fn argb4444_error(px: &[u32]) -> u64 {
    let mut err = 0u64;
    for &p in px {
        let [alpha, red, green, blue] = to_4444(p).map(|v| v * 17);
        let pm = |v: u32| (v * alpha + 127) / 255;
        let shown = [pm(blue), pm(green), pm(red), alpha];
        for (c, &v) in shown.iter().enumerate() {
            let d = i64::from(ch(p, c)) - i64::from(v);
            err += d.unsigned_abs().pow(2);
        }
    }
    err
}

/// The pixels in ARGB4444 (`w` x `h`): transparent ones with the colour
/// of a neighbour that is not (left, right, above, below), so that the
/// bilinear edges keep the element's colour.
fn argb4444(px: &[u32], w: usize, h: usize) -> Vec<u16> {
    let pack = |[a, r, g, b]: [u32; 4]| u16::try_from(a << 12 | r << 8 | g << 4 | b).unwrap_or(0);
    let mut out: Vec<u16> = px.iter().map(|&p| pack(to_4444(p))).collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if px[i] >> 24 != 0 {
                continue;
            }
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            if let Some(j) = near.into_iter().flatten().find(|&j| px[j] >> 24 != 0) {
                out[i] = pack(to_4444(px[j])) & 0x0FFF;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
