//! C-locale number formatting and parsing (not an ES file): the
//! `printf("%g")` / `printf("%.*g")`, `strtod`, `strtof` and `atoi` that ES
//! gets from the C library (`std::ostream << float`, `std::stof`,
//! pugixml's `get_value_double`...), written in Rust so no libc call is
//! needed.
//!
//! ES never calls `setlocale(LC_NUMERIC)`, so the "C" locale is the
//! reference: `.` as the decimal point, no grouping. The results are the
//! C library's, character for character (characterized against glibc and
//! musl in the tests):
//!
//! * `%g` rounds correctly (round half to even on exact ties, as the C
//!   libraries do in the default rounding mode) through Rust's exact
//!   `{:e}` formatting, then picks the `%f` or `%e` style by the decimal
//!   exponent and strips trailing zeros; infinities and NaNs print as
//!   `inf`, `-inf`, `nan`, `-nan`.
//! * `strtod` / `strtof` scan the longest prefix of C's grammar (leading
//!   white space, a sign, a decimal or hexadecimal number with its
//!   exponent, `inf`, `infinity`, `nan`, `nan(chars)`, case-insensitive),
//!   then convert it with Rust's correctly rounded parser (decimal) or an
//!   exact binary rounding (hexadecimal), and report `ERANGE` where the C
//!   library sets it: an overflow to infinity, or a nonzero number whose
//!   result is subnormal or zero and inexact (glibc). On musl targets,
//!   musl's own rules apply: `-nan` loses its sign, a rounding up into the
//!   next binade is not reported, and a hexadecimal number's range is
//!   judged on its first eight digits.
//! * `atoi` is glibc's `(int) strtol(s, NULL, 10)`.

use std::ffi::c_long;

/// `snprintf("%.*g", precision, value)` in the "C" locale.
pub fn format_g(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_owned();
    }
    // a precision of 0 is taken as 1
    let p = precision.max(1);
    // `d.ddde±X`, rounded to `p` significant digits (correctly, ties to even)
    let e_style = format!("{:.*e}", p - 1, value);
    let (mantissa, exp) = e_style.split_once('e').expect("{:e} has an exponent");
    let exp: i64 = exp.parse().expect("{:e} exponent");
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mantissa),
    };
    let digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();

    let mut out = String::with_capacity(p + 8);
    if negative {
        out.push('-');
    }
    if exp < -4 || exp >= p as i64 {
        // %e style: d[.ddd]e±XX
        out.push(char::from(digits[0]));
        push_fraction(&mut out, &digits[1..]);
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let magnitude = exp.unsigned_abs();
        if magnitude < 10 {
            out.push('0');
        }
        out.push_str(&magnitude.to_string());
    } else if exp >= 0 {
        // %f style, the point inside (or right after) the digits
        let point = exp as usize + 1;
        for &d in &digits[..point] {
            out.push(char::from(d));
        }
        push_fraction(&mut out, &digits[point..]);
    } else {
        // %f style, 0.000ddd
        out.push('0');
        let mut fraction = vec![b'0'; (-exp - 1) as usize];
        fraction.extend_from_slice(&digits);
        push_fraction(&mut out, &fraction);
    }
    out
}

/// Appends `.` and `digits` without their trailing zeros (nothing when
/// only zeros are left), as `%g` does without the `#` flag.
fn push_fraction(out: &mut String, digits: &[u8]) {
    let len = digits.iter().rposition(|&d| d != b'0').map_or(0, |i| i + 1);
    if len > 0 {
        out.push('.');
        for &d in &digits[..len] {
            out.push(char::from(d));
        }
    }
}

/// `std::ostream << float` / `<< double` with the default precision (6):
/// `%g`.
pub fn ostream_float(value: f32) -> String {
    format_g(f64::from(value), 6)
}

/// What [`strtod`] and [`strtof`] read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parsed<T> {
    /// The converted value (0 when nothing could be converted).
    pub value: T,
    /// The bytes of the prefix that was converted (C's `endptr - nptr`),
    /// 0 when no conversion could be performed.
    pub consumed: usize,
    /// Whether C sets `errno` to `ERANGE` (overflow, or an inexact
    /// subnormal or zero result).
    pub erange: bool,
}

/// C `strtod` on `s` (which, like a C string, ends at its first NUL).
pub fn strtod(s: &str) -> Parsed<f64> {
    let p = parse(s.as_bytes(), Float::F64);
    Parsed {
        value: p.value,
        consumed: p.consumed,
        erange: p.erange,
    }
}

/// C `strtof` on `s` (which, like a C string, ends at its first NUL).
pub fn strtof(s: &str) -> Parsed<f32> {
    let p = parse(s.as_bytes(), Float::F32);
    Parsed {
        // the value is already rounded to a float: the conversion is exact
        value: p.value as f32,
        consumed: p.consumed,
        erange: p.erange,
    }
}

/// C `atoi`: glibc's `(int) strtol(s, NULL, 10)` (leading spaces, sign,
/// decimal digits; `strtol` saturates to the `long` range before the
/// narrowing cast). No allocation (used in sort comparators).
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let negative = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let max = i128::from(c_long::MAX);
    let min = i128::from(c_long::MIN);
    let mut value: i128 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        value = value * 10 + i128::from(b[i] - b'0');
        if value > max + 1 {
            value = max + 1;
        }
        i += 1;
    }
    let value = if negative { -value } else { value }.clamp(min, max);
    // `c_long` is `i32` on 32-bit targets: the cast is needed on 64-bit ones
    #[allow(clippy::unnecessary_cast)]
    let value = value as c_long as i32;
    value
}

/// The target type of a conversion.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Float {
    F32,
    F64,
}

impl Float {
    /// Significand bits, including the implicit one.
    fn precision(self) -> i64 {
        match self {
            Float::F32 => 24,
            Float::F64 => 53,
        }
    }

    /// The exponent of the smallest normal number.
    fn min_exp(self) -> i64 {
        match self {
            Float::F32 => -126,
            Float::F64 => -1022,
        }
    }

    /// The exponent of the largest finite number.
    fn max_exp(self) -> i64 {
        match self {
            Float::F32 => 127,
            Float::F64 => 1023,
        }
    }

    fn min_positive(self) -> f64 {
        match self {
            Float::F32 => f64::from(f32::MIN_POSITIVE),
            Float::F64 => f64::MIN_POSITIVE,
        }
    }
}

/// C's `isspace` in the "C" locale.
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `s` starts with `word` (lowercase ASCII), ignoring ASCII case.
fn starts_with_ignore_case(s: &[u8], word: &[u8]) -> bool {
    s.len() >= word.len() && s[..word.len()].eq_ignore_ascii_case(word)
}

/// The conversion, the value rounded to `ty` and held as an `f64`.
fn parse(s: &[u8], ty: Float) -> Parsed<f64> {
    let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
    let none = Parsed {
        value: 0.0,
        consumed: 0,
        erange: false,
    };
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    let negative = s.get(i) == Some(&b'-');
    if matches!(s.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let sign = |v: f64| if negative { -v } else { v };
    let rest = &s[i..];

    if starts_with_ignore_case(rest, b"inf") {
        let len = if starts_with_ignore_case(rest, b"infinity") {
            8
        } else {
            3
        };
        return Parsed {
            value: sign(f64::INFINITY),
            consumed: i + len,
            erange: false,
        };
    }
    if starts_with_ignore_case(rest, b"nan") {
        let mut len = 3;
        // `nan(n-char-sequence)`: only taken with its closing parenthesis
        if rest.get(3) == Some(&b'(') {
            let chars = rest[4..]
                .iter()
                .take_while(|&&c| c.is_ascii_alphanumeric() || c == b'_')
                .count();
            if rest.get(4 + chars) == Some(&b')') {
                len = 4 + chars + 1;
            }
        }
        // glibc keeps the sign of `-nan`; musl's strtod returns a plain NaN
        let value = if cfg!(target_env = "musl") {
            f64::NAN
        } else {
            sign(f64::NAN)
        };
        return Parsed {
            value,
            consumed: i + len,
            erange: false,
        };
    }
    if rest.len() >= 2 && rest[0] == b'0' && (rest[1] | 0x20) == b'x' {
        return match parse_hex(&rest[2..], ty) {
            Some((value, len, erange)) => Parsed {
                value: sign(value),
                consumed: i + 2 + len,
                erange,
            },
            // "0x" without hexadecimal digits: the "0" alone is converted
            None => Parsed {
                value: sign(0.0),
                consumed: i + 1,
                erange: false,
            },
        };
    }
    match parse_decimal(rest, ty) {
        Some((value, len, erange)) => Parsed {
            value: sign(value),
            consumed: i + len,
            erange,
        },
        None => none,
    }
}

/// A decimal number (`ddd.ddde±dd`) at the start of `s`: its magnitude
/// rounded to `ty`, the bytes read and the `ERANGE` flag; `None` without
/// any digit.
fn parse_decimal(s: &[u8], ty: Float) -> Option<(f64, usize, bool)> {
    let digits = |from: usize| s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int_len = digits(0);
    let mut i = int_len;
    let mut frac_len = 0;
    if s.get(i) == Some(&b'.') {
        frac_len = digits(i + 1);
        i += 1 + frac_len;
    }
    if int_len == 0 && frac_len == 0 {
        return None;
    }
    let mantissa_end = i;
    // an exponent is only read with at least one digit
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(s.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_len = digits(j);
        if exp_len > 0 {
            i = j + exp_len;
        }
    }
    let text = std::str::from_utf8(&s[..i]).expect("ASCII");
    let value = match ty {
        Float::F64 => text.parse::<f64>().ok()?,
        Float::F32 => f64::from(text.parse::<f32>().ok()?),
    };
    let erange = if value.is_infinite() {
        true
    } else if value < ty.min_positive() {
        let nonzero = s[..mantissa_end].iter().any(|&c| matches!(c, b'1'..=b'9'));
        nonzero
            && (value == 0.0 || {
                let order = compare_decimal(&s[..i], mantissa_end, int_len, value);
                // musl (`decfloat`) does not report a rounding up to the
                // next power of two (its check of a carry into the next
                // binade clears its subnormal flag)
                order.is_ne()
                    && !(cfg!(target_env = "musl") && order.is_lt() && is_power_of_two(value))
            })
    } else {
        false
    };
    Some((value, i, erange))
}

/// How the decimal number `text` (its mantissa ending at `mantissa_end`,
/// with `int_len` integer digits, nonzero) compares with the positive
/// `value`. Only asked for subnormal results.
fn compare_decimal(
    text: &[u8],
    mantissa_end: usize,
    int_len: usize,
    value: f64,
) -> std::cmp::Ordering {
    let (digits, exp10) = significant_digits(text, mantissa_end, int_len);
    // the exact expansion of a subnormal double has at most 767
    // significant digits
    let exact = format!("{value:.800e}");
    let (m, e) = exact.split_once('e').expect("{:e} has an exponent");
    let m: Vec<u8> = m.bytes().filter(u8::is_ascii_digit).collect();
    let len = m.iter().rposition(|&d| d != b'0').map_or(0, |i| i + 1);
    let value_exp10: i64 = e.parse().expect("{:e} exponent");
    // both have a nonzero first digit: the exponents decide, then the
    // digits (a prefix is smaller)
    exp10
        .cmp(&value_exp10)
        .then_with(|| digits.as_slice().cmp(&m[..len]))
}

/// Whether the positive `value` is a power of two.
fn is_power_of_two(value: f64) -> bool {
    let bits = value.to_bits();
    let fraction = bits & ((1 << 52) - 1);
    fraction == 0 || (bits >> 52 == 0 && fraction.is_power_of_two())
}

/// The significant digits of a decimal number (no leading or trailing
/// zeros) and the decimal exponent of the first one (`d.ddd × 10^X`).
fn significant_digits(text: &[u8], mantissa_end: usize, int_len: usize) -> (Vec<u8>, i64) {
    let mantissa = &text[..mantissa_end];
    let mut exp10: i64 = 0;
    if let Some(e) = text[mantissa_end..].get(1..) {
        let (negative, e) = match e.first() {
            Some(b'-') => (true, &e[1..]),
            Some(b'+') => (false, &e[1..]),
            _ => (false, e),
        };
        let magnitude = e.iter().fold(0i64, |acc, &d| {
            acc.saturating_mul(10).saturating_add(i64::from(d - b'0'))
        });
        exp10 = if negative { -magnitude } else { magnitude };
    }
    let all: Vec<u8> = mantissa
        .iter()
        .copied()
        .filter(u8::is_ascii_digit)
        .collect();
    let leading = all.iter().take_while(|&&d| d == b'0').count();
    let end = all
        .iter()
        .rposition(|&d| d != b'0')
        .map_or(leading, |i| i + 1);
    let digits = all[leading..end].to_vec();
    let x = (int_len as i64) - 1 - (leading as i64);
    (digits, exp10.saturating_add(x))
}

/// A hexadecimal number after its `0x` (`hhh.hhhp±dd`): its magnitude
/// rounded to `ty`, the bytes read and the `ERANGE` flag; `None` without
/// any hexadecimal digit.
fn parse_hex(s: &[u8], ty: Float) -> Option<(f64, usize, bool)> {
    let mut mantissa: u64 = 0;
    // nonzero digits that did not fit in `mantissa`
    let mut sticky = false;
    let mut exp2: i64 = 0;
    let mut any_digit = false;
    let mut seen_point = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'.' && !seen_point {
            seen_point = true;
        } else if let Some(d) = char::from(c).to_digit(16) {
            any_digit = true;
            if mantissa < 1 << 60 {
                mantissa = (mantissa << 4) | u64::from(d);
                if seen_point {
                    exp2 -= 4;
                }
            } else {
                sticky |= d != 0;
                if !seen_point {
                    exp2 += 4;
                }
            }
        } else {
            break;
        }
        i += 1;
    }
    if !any_digit {
        return None;
    }
    let mantissa_end = i;
    let mut binary_exp: i64 = 0;
    // a binary exponent is only read with at least one digit
    if matches!(s.get(i), Some(b'p' | b'P')) {
        let mut j = i + 1;
        let negative = s.get(j) == Some(&b'-');
        if matches!(s.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let len = s[j..].iter().take_while(|c| c.is_ascii_digit()).count();
        if len > 0 {
            let magnitude = s[j..j + len]
                .iter()
                .fold(0i64, |acc, &d| {
                    acc.saturating_mul(10).saturating_add(i64::from(d - b'0'))
                })
                // far beyond any float's range, and no overflow below
                .min(1 << 40);
            binary_exp = if negative { -magnitude } else { magnitude };
            exp2 += binary_exp;
            i = j + len;
        }
    }
    let (value, inexact) = round_binary(mantissa, sticky, exp2, ty);
    let erange = if cfg!(target_env = "musl") {
        mantissa != 0
            && musl_hex_erange(
                &s[..mantissa_end],
                binary_exp,
                ty,
                value == 0.0 && mantissa.is_power_of_two() && !sticky,
            )
    } else if value.is_infinite() {
        true
    } else {
        value < ty.min_positive() && inexact
    };
    Some((value, i, erange))
}

/// musl's `ERANGE` for a nonzero hexadecimal number (`hexfloat`): set from
/// the exponent of its first eight significant digits only (so some
/// overflows to infinity and underflows to zero go unreported), or when
/// a power of two rounds to zero (`zero_power_of_two`: musl's rounding to
/// its intermediate precision only gives zero on that tie; other numbers
/// reach zero in its final scaling, unreported). `mantissa` is the text
/// between `0x` and the binary exponent `binary_exp`.
fn musl_hex_erange(mantissa: &[u8], binary_exp: i64, ty: Float, zero_power_of_two: bool) -> bool {
    // `LDBL_MANT_DIG`
    let long_double_digits: i64 = if cfg!(target_arch = "arm") {
        53
    } else if cfg!(any(target_arch = "x86", target_arch = "x86_64")) {
        64
    } else {
        113
    };
    // `emin`: the exponent of the smallest subnormal
    let emin = ty.min_exp() - ty.precision() + 1;
    // `rp`: where the point sits, in significant digits (leading zeros
    // skipped)
    let mut at = mantissa.iter().take_while(|&&c| c == b'0').count();
    let (mut rp, mut digits, mut point) = (0i64, 0i64, false);
    if mantissa.get(at) == Some(&b'.') {
        point = true;
        at += 1;
        let zeros = mantissa[at..].iter().take_while(|&&c| c == b'0').count();
        rp = -(zeros as i64);
        at += zeros;
    }
    for &c in &mantissa[at..] {
        if c == b'.' {
            rp = digits;
            point = true;
        } else {
            digits += 1;
        }
    }
    if !point {
        rp = digits;
    }
    let e2 = binary_exp + 4 * rp - 32;
    e2 > -emin || e2 < emin - 2 * long_double_digits || zero_power_of_two
}

/// `mantissa × 2^exp2` (plus `sticky` nonzero bits below `mantissa`)
/// rounded to the nearest `ty` (ties to even), as an `f64`; and whether
/// the rounding was inexact.
fn round_binary(mantissa: u64, sticky: bool, exp2: i64, ty: Float) -> (f64, bool) {
    if mantissa == 0 {
        return (0.0, false);
    }
    let lz = i64::from(mantissa.leading_zeros());
    let m = mantissa << lz;
    // the exponent of the leading bit
    let lead = exp2 - lz + 63;
    // the bits kept: the full precision for a normal number, fewer below
    let keep = if lead >= ty.min_exp() {
        ty.precision()
    } else {
        lead - (ty.min_exp() - ty.precision() + 1) + 1
    };
    let drop = 64 - keep;
    let (mut q, inexact, round_up) = if drop > 64 {
        (0u64, true, false)
    } else if drop == 64 {
        let rest = m << 1 != 0 || sticky;
        // exactly half the smallest step rounds to even (0)
        (0, true, m >> 63 == 1 && rest)
    } else {
        let q = m >> drop;
        let rem = m & ((1u64 << drop) - 1);
        let half = 1u64 << (drop - 1);
        let inexact = rem != 0 || sticky;
        let up = rem > half || (rem == half && (sticky || q & 1 == 1));
        (q, inexact, up)
    };
    if round_up {
        q += 1;
    }
    if q == 0 {
        return (0.0, inexact);
    }
    // q × 2^(lead - keep + 1), q below 2^54: exact while in range
    let scale = lead - keep + 1;
    let mut top = lead;
    if keep > 0 && q >> keep != 0 {
        // rounded up into the next binade
        top += 1;
    }
    if top > ty.max_exp() {
        return (f64::INFINITY, true);
    }
    (q as f64 * pow2(scale), inexact)
}

/// `2^k` as an `f64`, for `-1074 <= k <= 1023`.
fn pow2(k: i64) -> f64 {
    if k >= -1022 {
        f64::from_bits(((k + 1023) as u64) << 52)
    } else {
        f64::from_bits(1u64 << (k + 1074))
    }
}

#[cfg(test)]
mod tests;
