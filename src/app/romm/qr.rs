//! QR codes (ISO/IEC 18004), for the pairing page: a text of up to 425
//! bytes, byte mode, error correction level L (a screen has no dirt, and
//! fewer modules are easier to scan from a couch).

/// For each version from 1: the error correction bytes of a block and the
/// number of blocks, at level L.
const BLOCKS: [(usize, usize); 13] = [
    (7, 1),
    (10, 1),
    (15, 1),
    (20, 1),
    (26, 1),
    (18, 2),
    (20, 2),
    (24, 2),
    (30, 2),
    (18, 4),
    (20, 4),
    (24, 4),
    (26, 4),
];

/// A QR code: `size` x `size` modules, without its quiet zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrCode {
    pub size: usize,
    dark: Vec<bool>,
}

/// Multiplies in GF(2^8), modulo x^8 + x^4 + x^3 + x^2 + 1.
fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0;
    while b != 0 {
        if b & 1 != 0 {
            product ^= a;
        }
        a = (a << 1) ^ if a & 0x80 != 0 { 0x1d } else { 0 };
        b >>= 1;
    }
    product
}

/// The Reed-Solomon remainder of `data`: `n` bytes.
fn error_correction(data: &[u8], n: usize) -> Vec<u8> {
    // the generator: the product of (x - 2^i), its leading 1 left out
    let mut generator = vec![0u8; n];
    generator[n - 1] = 1;
    let mut root = 1;
    for _ in 0..n {
        for i in 0..n {
            generator[i] = multiply(generator[i], root);
            if i + 1 < n {
                generator[i] ^= generator[i + 1];
            }
        }
        root = multiply(root, 2);
    }
    let mut remainder = vec![0u8; n];
    for byte in data {
        let factor = byte ^ remainder[0];
        remainder.rotate_left(1);
        remainder[n - 1] = 0;
        for (r, g) in remainder.iter_mut().zip(&generator) {
            *r ^= multiply(*g, factor);
        }
    }
    remainder
}

/// The centers of the alignment patterns.
fn alignment(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let count = version / 7 + 2;
    let last = version * 4 + 10;
    let step = (version * 4 + count * 2 + 1) / (count * 2 - 2) * 2;
    let mut centers: Vec<usize> = (0..count - 1).map(|i| last - i * step).collect();
    centers.push(6);
    centers.reverse();
    centers
}

/// The bytes a version holds, error correction included.
fn total_bytes(version: usize) -> usize {
    let mut bits = (16 * version + 128) * version + 64;
    if version >= 2 {
        let n = version / 7 + 2;
        bits -= (25 * n - 10) * n - 55;
        if version >= 7 {
            bits -= 36;
        }
    }
    bits / 8
}

fn data_bytes(version: usize) -> usize {
    let (ec, blocks) = BLOCKS[version - 1];
    total_bytes(version) - ec * blocks
}

struct Grid {
    size: usize,
    dark: Vec<bool>,
    /// The modules the data does not go to.
    fixed: Vec<bool>,
}

impl Grid {
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.dark[i] = dark;
        self.fixed[i] = true;
    }

    fn patterns(&mut self, version: usize) {
        let size = self.size;
        for i in 0..size {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            for dy in 0..9 {
                for dx in 0..9 {
                    let (x, y) = ((cx + dx).wrapping_sub(4), (cy + dy).wrapping_sub(4));
                    if x < size && y < size {
                        let ring = dx.abs_diff(4).max(dy.abs_diff(4));
                        self.set(x, y, ring != 2 && ring != 4);
                    }
                }
            }
        }
        let centers = alignment(version);
        let last = centers.len().saturating_sub(1);
        for (i, &cx) in centers.iter().enumerate() {
            for (j, &cy) in centers.iter().enumerate() {
                if (i == 0 && (j == 0 || j == last)) || (i == last && j == 0) {
                    continue; // a corner's
                }
                for dy in 0..5usize {
                    for dx in 0..5usize {
                        let ring = dx.abs_diff(2).max(dy.abs_diff(2));
                        self.set(cx + dx - 2, cy + dy - 2, ring != 1);
                    }
                }
            }
        }
        self.format(0);
        if version >= 7 {
            let mut remainder = version;
            for _ in 0..12 {
                remainder = (remainder << 1) ^ ((remainder >> 11) * 0x1f25);
            }
            let bits = version << 12 | remainder;
            for i in 0..18 {
                let dark = bits >> i & 1 != 0;
                let (a, b) = (size - 11 + i % 3, i / 3);
                self.set(a, b, dark);
                self.set(b, a, dark);
            }
        }
    }

    /// The format information: level L and the mask.
    fn format(&mut self, mask: usize) {
        let data = 1 << 3 | mask;
        let mut remainder = data;
        for _ in 0..10 {
            remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537);
        }
        let bits = (data << 10 | remainder) ^ 0x5412;
        let bit = |i: usize| bits >> i & 1 != 0;
        for i in 0..6 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        let size = self.size;
        for i in 0..8 {
            self.set(size - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, size - 15 + i, bit(i));
        }
        self.set(8, size - 8, true);
    }

    /// The bits of `bytes`, in columns of two from the right, up and down.
    fn data(&mut self, bytes: &[u8]) {
        let size = self.size;
        let mut i = 0;
        let mut right = size - 1;
        let mut up = true;
        loop {
            for n in 0..size {
                let y = if up { size - 1 - n } else { n };
                for x in [right, right - 1] {
                    let at = y * size + x;
                    if !self.fixed[at] && i < bytes.len() * 8 {
                        self.dark[at] = bytes[i / 8] >> (7 - i % 8) & 1 != 0;
                        i += 1;
                    }
                }
            }
            up = !up;
            right = match right {
                1 => return,
                8 => 5, // the timing column
                r => r - 2,
            };
        }
    }

    fn mask(&mut self, mask: usize) {
        for y in 0..self.size {
            for x in 0..self.size {
                let i = y * self.size + x;
                let flip = match mask {
                    0 => (x + y) % 2,
                    1 => y % 2,
                    2 => x % 3,
                    3 => (x + y) % 3,
                    4 => (x / 3 + y / 2) % 2,
                    5 => x * y % 2 + x * y % 3,
                    6 => (x * y % 2 + x * y % 3) % 2,
                    _ => ((x + y) % 2 + x * y % 3) % 2,
                } == 0;
                self.dark[i] ^= flip && !self.fixed[i];
            }
        }
    }

    /// How hard the code is to read: the mask with the least is used.
    fn penalty(&self) -> usize {
        let size = self.size;
        let mut score = 0;
        let row = |a: usize, b: usize| self.dark[a * size + b];
        let column = |a: usize, b: usize| self.dark[b * size + a];
        for line in 0..size {
            for get in [&row as &dyn Fn(usize, usize) -> bool, &column] {
                let mut run = 0;
                let mut history = 0u32;
                for i in 0..size {
                    let dark = get(line, i);
                    run = if i > 0 && get(line, i - 1) == dark {
                        run + 1
                    } else {
                        1
                    };
                    score += match run {
                        5 => 3,
                        6.. => 1,
                        _ => 0,
                    };
                    // what looks like a corner
                    history = (history << 1 | u32::from(dark)) & 0x7ff;
                    if i >= 10 && (history == 0x5d0 || history == 0x05d) {
                        score += 40;
                    }
                }
            }
        }
        for y in 0..size - 1 {
            for x in 0..size - 1 {
                let c = row(y, x);
                if c == row(y, x + 1) && c == row(y + 1, x) && c == row(y + 1, x + 1) {
                    score += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|d| **d).count();
        score + (dark * 20).abs_diff(size * size * 10) / (size * size) * 10
    }
}

impl QrCode {
    /// `text` as a QR code, `None` when it is too long.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.as_bytes();
        let version = (1..=BLOCKS.len()).find(|v| {
            let header = if *v < 10 { 2 } else { 3 };
            text.len() + header <= data_bytes(*v)
        })?;

        // the mode (4 bits), the length (8 or 16), the text, the end
        let capacity = data_bytes(version);
        let mut data = Vec::with_capacity(capacity);
        let mut carry = 4u8;
        let length = u16::try_from(text.len()).ok()?.to_be_bytes();
        let length = if version < 10 { &length[1..] } else { &length };
        for byte in length.iter().chain(text) {
            data.push(carry << 4 | byte >> 4);
            carry = byte & 0xf;
        }
        data.push(carry << 4);
        for pad in [0xec, 0x11].iter().cycle() {
            if data.len() >= capacity {
                break;
            }
            data.push(*pad);
        }

        // the blocks, then their bytes in turn
        let (ec, count) = BLOCKS[version - 1];
        let short = capacity / count;
        let long_blocks = capacity % count;
        let mut blocks = Vec::with_capacity(count);
        let mut rest = data.as_slice();
        for i in 0..count {
            let (block, after) = rest.split_at(short + usize::from(i >= count - long_blocks));
            blocks.push((block, error_correction(block, ec)));
            rest = after;
        }
        let mut bytes = Vec::with_capacity(total_bytes(version));
        for i in 0..=short {
            bytes.extend(blocks.iter().filter_map(|(b, _)| b.get(i)));
        }
        for i in 0..ec {
            bytes.extend(blocks.iter().map(|(_, e)| e[i]));
        }

        let size = version * 4 + 17;
        let mut grid = Grid {
            size,
            dark: vec![false; size * size],
            fixed: vec![false; size * size],
        };
        grid.patterns(version);
        grid.data(&bytes);
        let mut best = (usize::MAX, 0);
        for mask in 0..8 {
            grid.format(mask);
            grid.mask(mask);
            best = best.min((grid.penalty(), mask));
            grid.mask(mask); // back
        }
        grid.format(best.1);
        grid.mask(best.1);
        Some(Self {
            size,
            dark: grid.dark,
        })
    }

    #[cfg(test)]
    fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    /// The dark runs of each row: x, y and length, in modules.
    pub fn runs(&self) -> Vec<(usize, usize, usize)> {
        let mut runs: Vec<(usize, usize, usize)> = Vec::new();
        for (i, _) in self.dark.iter().enumerate().filter(|(_, d)| **d) {
            let (x, y) = (i % self.size, i / self.size);
            match runs.last_mut() {
                Some(r) if r.1 == y && r.0 + r.2 == x => r.2 += 1,
                _ => runs.push((x, y, 1)),
            }
        }
        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacities_of_the_standard() {
        let capacity: Vec<usize> = (1..=13)
            .map(|v| data_bytes(v) - if v < 10 { 2 } else { 3 })
            .collect();
        assert_eq!(
            capacity,
            [17, 32, 53, 78, 106, 134, 154, 192, 230, 271, 321, 367, 425]
        );
        assert_eq!(alignment(7), [6, 22, 38]);
        assert_eq!(alignment(13), [6, 34, 62]);
    }

    #[test]
    fn error_correction_of_the_standard() {
        // ISO/IEC 18004, annex I: "01234567" at 1-M
        let data = [
            0x10, 0x20, 0x0c, 0x56, 0x61, 0x80, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11, 0xec, 0x11,
            0xec, 0x11,
        ];
        assert_eq!(
            error_correction(&data, 10),
            [0xa5, 0x24, 0xd4, 0xc1, 0xed, 0x36, 0xc7, 0x87, 0x2c, 0x55]
        );
    }

    /// The text of a code, read back as a scanner does (no correction).
    fn read(code: &QrCode) -> String {
        let version = (code.size - 17) / 4;
        let mut mask = 0;
        for i in 0..3 {
            // bits 10 to 12 of the format, unmasked
            mask |= usize::from(code.is_dark(4 - i, 8)) << i;
        }
        mask ^= 0x5412 >> 10 & 7;
        let mut grid = Grid {
            size: code.size,
            dark: code.dark.clone(),
            fixed: vec![false; code.size * code.size],
        };
        grid.patterns(version);
        grid.mask(mask);
        // where each bit went: the data of a code numbering them
        let mut bytes = vec![0u8; total_bytes(version)];
        for (i, byte) in bytes.iter_mut().enumerate() {
            for bit in 0..8 {
                let mut probe = Grid {
                    size: code.size,
                    dark: vec![false; code.size * code.size],
                    fixed: grid.fixed.clone(),
                };
                let mut data = vec![0u8; total_bytes(version)];
                data[i] = 0x80 >> bit;
                probe.data(&data);
                let at = probe.dark.iter().position(|d| *d).unwrap();
                *byte |= u8::from(grid.dark[at]) << (7 - bit);
            }
        }
        let (_, count) = BLOCKS[version - 1];
        let capacity = data_bytes(version);
        let (short, long) = (capacity / count, capacity % count);
        let mut data = Vec::new();
        for b in 0..count {
            for i in 0..short {
                data.push(bytes[i * count + b]);
            }
            if b >= count - long {
                data.push(bytes[short * count + b - (count - long)]);
            }
        }
        let nibble = |i: usize| data[i / 2] >> (4 * (1 - i % 2)) & 0xf;
        assert_eq!(nibble(0), 4);
        let mut at = 1;
        let mut next = || {
            at += 2;
            nibble(at - 2) << 4 | nibble(at - 1)
        };
        let mut length = usize::from(next());
        if version >= 10 {
            length = length << 8 | usize::from(next());
        }
        String::from_utf8((0..length).map(|_| next()).collect()).unwrap()
    }

    #[test]
    fn what_is_written_is_read_back() {
        for length in [5, 60, 150, 280] {
            let url = format!("http://nas.local:8080/{}", "aZ9-".repeat(80));
            let text = &url[..length];
            assert_eq!(read(&QrCode::new(text).unwrap()), text);
        }
        assert_eq!(QrCode::new(&"a".repeat(426)), None);
    }

    #[test]
    fn runs_cover_the_dark_modules() {
        let code = QrCode::new("http://nas").unwrap();
        let runs = code.runs();
        assert_eq!(runs[0], (0, 0, 7)); // the corner
        assert_eq!(
            runs.iter().map(|r| r.2).sum::<usize>(),
            code.dark.iter().filter(|d| **d).count()
        );
    }
}
