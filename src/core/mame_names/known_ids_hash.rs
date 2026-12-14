// The bit positions of a name in the known-ids filter: shared by the build
// script, which sets them for every id of the bundled databases, and by
// `mame_names::known_ids`, which tests them (both `include!` this file).

/// The filter's hash functions: FNV-1a (64 bits) of the name, mixed by two
/// `SplitMix64` finalizers into two independent hashes combined
/// Kirsch-Mitzenmacher style; `bits` bits, `hashes` positions.
fn known_ids_positions(name: &[u8], bits: u64, hashes: u32) -> impl Iterator<Item = u64> {
    fn mix(mut z: u64) -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in name {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let h1 = mix(h);
    let h2 = mix(h ^ 0x9e37_79b9_7f4a_7c15) | 1;
    (0..u64::from(hashes)).map(move |i| h1.wrapping_add(i.wrapping_mul(h2)) % bits)
}
