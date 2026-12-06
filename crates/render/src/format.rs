//! Number formatting as upstream's `core/utils.js` does it, so text on the
//! map and in the HUD reads the same.

/// JS `Number.prototype.toFixed(digits)` for finite numbers below 1e21:
/// rounds to the nearest, ties away from zero on the exact binary value.
/// Rust's `{:.N}` rounds exact ties to even, so ties are handled here.
pub fn js_to_fixed(x: f64, digits: usize) -> String {
    let exact = format!("{:.80}", x.abs());
    let dot = exact.find('.').unwrap_or(exact.len());
    let tail = &exact[(dot + 1 + digits).min(exact.len())..];
    let is_tie = tail.starts_with('5') && tail[1..].bytes().all(|b| b == b'0');
    let s = if is_tie {
        // Nudge past the tie so `{:.N}` rounds up in magnitude.
        let nudge = 10f64.powi(-(digits as i32) - 2);
        format!("{:.*}", digits, x.abs() + nudge)
    } else {
        format!("{:.*}", digits, x.abs())
    };
    if x < 0.0 && s.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        format!("-{s}")
    } else {
        s
    }
}

/// JS `String(number)` for the values `formatBigNumber` produces (one
/// decimal at most, below 1e21): Rust's shortest round-trip form matches.
fn js_number_to_string(x: f64) -> String {
    if x == x.trunc() {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// `round1Digit(n)`.
pub fn round1_digit(n: f64) -> f64 {
    (n * 10.0).floor() / 10.0
}

/// `formatBigNumber(num)` with the English separator and suffixes.
pub fn format_big_number(num: f64) -> String {
    let sign = if num < 0.0 { "-" } else { "" };
    let mut num = num.abs();
    if num > 1e54 {
        return format!("{sign}inf");
    }
    let integer = num == num.trunc();
    if num < 10.0 && !integer {
        return format!("{sign}{}", js_to_fixed(num, 2));
    }
    if num < 50.0 && !integer {
        return format!("{sign}{}", js_to_fixed(num, 1));
    }
    num = num.floor();
    if num < 1000.0 {
        return format!("{sign}{}", js_number_to_string(num));
    }
    let mut leading = num;
    let mut suffix = "";
    for s in ["k", "M", "B", "T"] {
        leading /= 1000.0;
        suffix = s;
        if leading < 1000.0 {
            break;
        }
    }
    let text = js_number_to_string(round1_digit(leading)).replacen(".0", "", 1);
    format!("{sign}{text}{suffix}")
}

/// `formatBigNumberFull(num)` for whole counts, with the English `,`.
pub fn format_big_number_full(num: u64) -> String {
    if num < 1000 {
        return num.to_string();
    }
    let mut rest = num;
    let mut out = String::new();
    while rest >= 1000 {
        out = format!("{:03},{out}", rest % 1000);
        rest /= 1000;
    }
    out = format!("{rest},{out}");
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_upstream() {
        // Expected values from running upstream's formatBigNumber in node.
        let cases = [
            (0.0, "0"),
            (7.0, "7"),
            (0.125, "0.13"),
            (2.5, "2.50"),
            (12.25, "12.3"),
            (49.95, "50.0"),
            (999.0, "999"),
            (1000.0, "1k"),
            (1250.0, "1.2k"),
            (15900.0, "15.9k"),
            (999_999.0, "999.9k"),
            (1_000_000.0, "1M"),
            (2_345_678_901.0, "2.3B"),
            (-1500.0, "-1.5k"),
        ];
        for (n, want) in cases {
            assert_eq!(format_big_number(n), want, "formatBigNumber({n})");
        }
    }

    #[test]
    fn big_numbers_in_full() {
        assert_eq!(format_big_number_full(999), "999");
        assert_eq!(format_big_number_full(1000), "1,000");
        assert_eq!(format_big_number_full(1234567), "1,234,567");
    }
}
