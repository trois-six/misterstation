#![allow(unsafe_code)]

use super::*;
use std::ffi::CString;

/// The C library's `snprintf("%.*g")`.
fn libc_g(value: f64, precision: usize) -> String {
    let mut buf = [0u8; 512];
    // SAFETY: the buffer is writable for its length and the format string
    // takes exactly an int and a double.
    let len = unsafe {
        libc::snprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%.*g".as_ptr(),
            precision as libc::c_int,
            value,
        )
    };
    String::from_utf8_lossy(&buf[..usize::try_from(len).unwrap()]).into_owned()
}

/// errno of the calling thread.
fn errno() -> &'static mut libc::c_int {
    // SAFETY: errno is thread-local and lives as long as the thread.
    unsafe { &mut *libc::__errno_location() }
}

/// The C library's `strtod`: value, bytes consumed, `ERANGE`.
fn libc_strtod(s: &str) -> (f64, usize, bool) {
    let c = CString::new(s).unwrap();
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    *errno() = 0;
    // SAFETY: `c` is NUL terminated and `end` is a valid out pointer.
    let v = unsafe { libc::strtod(c.as_ptr(), &raw mut end) };
    let erange = *errno() == libc::ERANGE;
    let consumed = end as usize - c.as_ptr() as usize;
    (v, consumed, erange)
}

/// The C library's `strtof`: value, bytes consumed, `ERANGE`.
fn libc_strtof(s: &str) -> (f32, usize, bool) {
    let c = CString::new(s).unwrap();
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    *errno() = 0;
    // SAFETY: `c` is NUL terminated and `end` is a valid out pointer.
    let v = unsafe { libc::strtof(c.as_ptr(), &raw mut end) };
    let erange = *errno() == libc::ERANGE;
    let consumed = end as usize - c.as_ptr() as usize;
    (v, consumed, erange)
}

/// A deterministic xorshift generator (no seed from the system: the
/// failures replay).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn same_f64(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
        || (a.is_nan() && b.is_nan() && a.is_sign_negative() == b.is_sign_negative())
}

#[test]
fn g_matches_the_reference_outputs() {
    // printed by glibc 2.41 (and musl 1.2) in the C locale
    let cases: &[(f64, usize, &str)] = &[
        (0.0, 6, "0"),
        (-0.0, 6, "-0"),
        (6.0, 6, "6"),
        (0.1, 6, "0.1"),
        (1234567.0, 6, "1.23457e+06"),
        (1234565.0, 6, "1.23456e+06"),
        (123456.0, 6, "123456"),
        (0.0001, 6, "0.0001"),
        (0.00001, 6, "1e-05"),
        (1e100, 6, "1e+100"),
        (-2.5, 6, "-2.5"),
        (f64::from(0.1f32), 6, "0.1"),
        (f64::from(0.1f32), 9, "0.100000001"),
        (0.1, 17, "0.10000000000000001"),
        (1.0 / 3.0, 17, "0.33333333333333331"),
        (2.5, 0, "2"),
        (3.5, 1, "4"),
        (f64::INFINITY, 6, "inf"),
        (f64::NEG_INFINITY, 6, "-inf"),
        (f64::NAN, 6, "nan"),
        (-f64::NAN, 6, "-nan"),
        (5e-324, 17, "4.9406564584124654e-324"),
        (f64::MAX, 17, "1.7976931348623157e+308"),
        (100.0, 2, "1e+02"),
        (99.5, 2, "1e+02"),
        (0.000123456789, 9, "0.000123456789"),
    ];
    for &(value, precision, expected) in cases {
        assert_eq!(
            format_g(value, precision),
            expected,
            "{value:e} %.{precision}g"
        );
    }
    assert_eq!(ostream_float(6.0), "6");
    assert_eq!(ostream_float(0.1), "0.1");
    assert_eq!(ostream_float(1234567.0), "1.23457e+06");
}

#[test]
fn g_matches_the_c_library() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for i in 0..60_000 {
        let value = match i % 4 {
            // any bit pattern
            0 => f64::from_bits(rng.next()),
            // a float widened, as `<< float` does
            1 => f64::from(f32::from_bits(rng.next() as u32)),
            // numbers of a usual size, some with few digits
            2 => (rng.next() % 2_000_000) as f64 / [1.0, 10.0, 100.0, 1000.0, 7.0][rng.below(5)],
            _ => {
                (rng.next() as i64 >> rng.below(64)) as f64 * 10f64.powi(rng.below(40) as i32 - 20)
            }
        };
        let precision = rng.below(19);
        assert_eq!(
            format_g(value, precision),
            libc_g(value, precision),
            "{value:e} %.{precision}g"
        );
    }
}

#[test]
fn parsing_matches_the_reference_values() {
    // (input, value, consumed, ERANGE) as glibc's strtod gives them
    let cases: &[(&str, f64, usize, bool)] = &[
        ("", 0.0, 0, false),
        ("abc", 0.0, 0, false),
        ("1.5", 1.5, 3, false),
        ("  \t\n-2.5e3xyz", -2500.0, 10, false),
        ("+.5", 0.5, 3, false),
        ("5.", 5.0, 2, false),
        (".", 0.0, 0, false),
        ("-", 0.0, 0, false),
        ("1e", 1.0, 1, false),
        ("1e+", 1.0, 1, false),
        ("1e-2", 0.01, 4, false),
        ("0x1p4", 16.0, 5, false),
        ("0x1.8p1", 3.0, 7, false),
        ("0X.8", 0.5, 4, false),
        ("0x", 0.0, 1, false),
        ("-0x", -0.0, 2, false),
        ("0x.p1", 0.0, 1, false),
        ("0x1p", 1.0, 3, false),
        ("inf", f64::INFINITY, 3, false),
        ("-Infinity", f64::NEG_INFINITY, 9, false),
        ("infinit", f64::INFINITY, 3, false),
        ("nan(abc)x", f64::NAN, 8, false),
        ("nan(ab", f64::NAN, 3, false),
        ("1e400", f64::INFINITY, 5, true),
        ("-1e400", f64::NEG_INFINITY, 6, true),
        ("1e-400", 0.0, 6, true),
        ("0e-400", 0.0, 6, false),
        // musl does not report a rounding up to a power of two
        (
            "4.9406564584124654e-324",
            5e-324,
            23,
            !cfg!(target_env = "musl"),
        ),
        ("7.4e-324", 5e-324, 8, true),
        ("0x1p-1074", 5e-324, 9, false),
        ("2.2250738585072014e-308", f64::MIN_POSITIVE, 23, false),
        // musl's hexfloat only sees an overflow beyond 2^1106 here
        (
            "0x1.fffffffffffff8p1023",
            f64::INFINITY,
            23,
            !cfg!(target_env = "musl"),
        ),
        ("0x1p1200", f64::INFINITY, 8, true),
        ("1.5\u{0}9", 1.5, 3, false),
    ];
    for &(input, value, consumed, erange) in cases {
        let p = strtod(input);
        assert!(
            same_f64(p.value, value) || (value.is_nan() && p.value.is_nan()),
            "{input:?}: {p:?}"
        );
        assert_eq!(
            (p.consumed, p.erange),
            (consumed, erange),
            "{input:?}: {p:?}"
        );
    }
    let f = strtof("1e-45");
    assert_eq!(
        (f.value, f.consumed, f.erange),
        (1e-45, 5, !cfg!(target_env = "musl"))
    );
    let f = strtof("2.1e-45");
    assert_eq!((f.value, f.erange), (1e-45, true));
    let f = strtof("3.4028236e38");
    assert_eq!((f.value, f.erange), (f32::INFINITY, true));
    let f = strtof("0.1");
    assert_eq!((f.value, f.consumed, f.erange), (0.1, 3, false));
}

/// A random string of the characters C's number grammar cares about.
fn random_input(rng: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "0",
        "1",
        "5",
        "9",
        "00",
        "123",
        "999999999999999999",
        ".",
        "e",
        "E",
        "+",
        "-",
        "x",
        "X",
        "p",
        "P",
        "a",
        "f",
        "F",
        "inf",
        "INFINITY",
        "nan",
        "NaN(",
        ")",
        "_",
        " ",
        "\t",
        "e30",
        "e-30",
        "e308",
        "e-310",
        "e-330",
        "e38",
        "e-40",
        "e-46",
        "p-1074",
        "p-1080",
        "p1024",
        "p-149",
        "p127",
        "p128",
        "0x",
        "0x1.",
        "1.17549435",
        "2.2250738585072011",
        "4.94065645841",
        "1.4012984",
        "ffffffffffffffffff",
        "8000000000000001",
    ];
    let mut s = String::new();
    for _ in 0..1 + rng.below(6) {
        s.push_str(PIECES[rng.below(PIECES.len())]);
    }
    s
}

#[test]
fn parsing_matches_the_c_library() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for i in 0..60_000 {
        let input = if i % 5 == 0 {
            // the shortest representation of a random double or float
            if i % 2 == 0 {
                format!("{:e}", f64::from_bits(rng.next()))
            } else {
                format!("{:?}", f32::from_bits(rng.next() as u32))
            }
        } else {
            random_input(&mut rng)
        };
        let (value, consumed, erange) = libc_strtod(&input);
        let p = strtod(&input);
        assert!(
            same_f64(p.value, value),
            "strtod({input:?}): {p:?} vs {value:e}"
        );
        assert_eq!(
            (p.consumed, p.erange),
            (consumed, erange),
            "strtod({input:?}): {p:?}"
        );
        let (value, consumed, erange) = libc_strtof(&input);
        let p = strtof(&input);
        assert!(
            same_f64(f64::from(p.value), f64::from(value)),
            "strtof({input:?}): {p:?} vs {value:e}"
        );
        assert_eq!(
            (p.consumed, p.erange),
            (consumed, erange),
            "strtof({input:?}): {p:?}"
        );
    }
}

#[test]
fn atoi_is_the_c_librarys() {
    for input in [
        "42",
        "  42abc",
        "-7",
        "+3",
        "",
        "x1",
        "1-4",
        "\t\n 12 34",
        "1e3",
        "- 1",
        "+-1",
        "2147483647",
        "-2147483648",
        "007",
    ] {
        let c = CString::new(input).unwrap();
        // SAFETY: `c` is a valid NUL-terminated string.
        let expected = unsafe { libc::atoi(c.as_ptr()) };
        assert_eq!(atoi(input), expected, "atoi({input:?})");
    }
    // glibc's `strtol` saturates to the `long` range before the cast
    #[cfg(all(target_env = "gnu", target_pointer_width = "64"))]
    {
        assert_eq!(atoi("3000000000"), -1_294_967_296);
        assert_eq!(atoi("99999999999999999999"), -1);
        assert_eq!(atoi("-99999999999999999999"), 0);
    }
}
