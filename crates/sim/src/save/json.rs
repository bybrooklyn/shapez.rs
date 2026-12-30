//! `JSON.parse` and `JSON.stringify` for [`Value`]: what the puzzle API
//! sends and receives, and the puzzle data the editor submits.

use super::value::{Key, Object, Value};

/// `JSON.parse(text)`. Errors name the byte offset where parsing stopped.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser {
        parallel: true,
        text,
        s: text.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("unexpected token at {}", p.i));
    }
    Ok(v)
}

/// `JSON.stringify(value)` (no spacing; non-finite numbers become `null`).
pub fn stringify(value: &Value) -> String {
    let mut out = Vec::new();
    write(&mut out, value);
    String::from_utf8(out).expect("JSON text from strings is UTF-8")
}

/// [`stringify`] onto the end of `out` (for a text made of many values).
pub fn stringify_onto(out: &mut Vec<u8>, value: &Value) {
    write(out, value);
}

/// A JS number as `String(n)` writes it.
pub fn number_to_string(n: f64) -> String {
    let mut out = Vec::new();
    write_number(&mut out, n);
    String::from_utf8(out).expect("numbers are ASCII")
}

/// The largest integer every smaller one of is an exact `f64` (2^53).
const SAFE_INTEGER: f64 = 9_007_199_254_740_992.0;

/// [`number_to_string`] onto `out`. A save is mostly whole numbers
/// (uids, tiles, counts): those are written as integers straight into the
/// text, without formatting a float or a `String` each.
pub(crate) fn write_number(out: &mut Vec<u8>, n: f64) {
    if n.fract() == 0.0 && n.abs() < SAFE_INTEGER {
        if n == 0.0 {
            out.push(b'0');
            return;
        }
        write_integer(out, n as i64);
        return;
    }
    // Most fractions in a save are rounded to four places (`round4`).
    // Under 10^9 a double's neighbours are far closer together than 10^-4,
    // so the shortest text that reads back as `n` is those four places
    // with the trailing zeros dropped: what `{n}` writes, without the
    // general float formatting.
    if n.abs() < 1e9 {
        let k = (n * 10_000.0).round();
        if k / 10_000.0 == n {
            let k = k as i64;
            if k < 0 {
                out.push(b'-');
            }
            let k = k.unsigned_abs();
            write_integer(out, (k / 10_000) as i64);
            let mut frac = k % 10_000;
            let mut places = 4;
            while frac % 10 == 0 {
                frac /= 10;
                places -= 1;
            }
            out.push(b'.');
            let digits = [
                b'0' + (frac / 1000 % 10) as u8,
                b'0' + (frac / 100 % 10) as u8,
                b'0' + (frac / 10 % 10) as u8,
                b'0' + (frac % 10) as u8,
            ];
            out.extend_from_slice(&digits[4 - places..]);
            return;
        }
    }
    if (1e-6..1e21).contains(&n.abs()) && n.fract() != 0.0 {
        use std::io::Write;
        write!(out, "{n}").expect("writing to a Vec");
        return;
    }
    out.extend_from_slice(slow_number_to_string(n).as_bytes());
}

/// A whole number's decimal digits.
fn write_integer(out: &mut Vec<u8>, mut v: i64) {
    if v == 0 {
        out.push(b'0');
        return;
    }
    if v < 0 {
        out.push(b'-');
        v = -v;
    }
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    while v > 0 {
        at -= 1;
        digits[at] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    out.extend_from_slice(&digits[at..]);
}

/// The cases [`write_number`] has no fast way for (huge integers,
/// exponents, infinities).
fn slow_number_to_string(n: f64) -> String {
    if !n.is_finite() {
        return "null".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.fract() == 0.0 && n.abs() < 1e21 {
        return format!("{n:.0}");
    }
    let abs = n.abs();
    if (1e-6..1e21).contains(&abs) {
        return format!("{n}");
    }
    // Exponent form: "1.5e+21", "1e-7".
    let s = format!("{n:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

fn write(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Number(n) => write_number(out, *n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push(b'[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write(out, v);
            }
            out.push(b']');
        }
        Value::Object(o) => {
            out.push(b'{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_string(out, k);
                out.push(b':');
                write(out, v);
            }
            out.push(b'}');
        }
    }
}

pub(crate) fn write_string(out: &mut Vec<u8>, s: &str) {
    out.push(b'"');
    if !s.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\') {
        out.extend_from_slice(s.as_bytes());
        out.push(b'"');
        return;
    }
    for c in s.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\u{8}' => out.extend_from_slice(b"\\b"),
            '\u{c}' => out.extend_from_slice(b"\\f"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes())
            }
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.push(b'"');
}

/// The shortest list [`Parser::lines_in_parallel`] splits between threads.
#[cfg(not(target_arch = "wasm32"))]
const MIN_PARALLEL_BYTES: usize = 1 << 20;

struct Parser<'a> {
    /// Whether long lists may be split between threads (off inside them).
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a page has no threads")
    )]
    parallel: bool,
    /// The text, already known to be UTF-8, and its bytes.
    text: &'a str,
    s: &'a [u8],
    i: usize,
}

const MAX_DEPTH: usize = 256;

impl Parser<'_> {
    fn ws(&mut self) {
        while self
            .s
            .get(self.i)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.i += 1;
        }
    }

    fn err<T>(&self) -> Result<T, String> {
        Err(format!("unexpected token at {}", self.i))
    }

    fn literal(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            self.err()
        }
    }

    /// A long list written a value to a line (`[`, then lines ending in
    /// `,`, then `]`, as a save's buildings and belt paths are), parsed a
    /// part per core. JSON strings can't hold a newline, so the list ends
    /// at the first newline followed by `]`; if any line isn't one whole
    /// value (a file edited by hand, say), the list is read as any other.
    #[cfg(not(target_arch = "wasm32"))]
    fn lines_in_parallel(&mut self, depth: usize) -> Option<Vec<Value>> {
        let open = self.i;
        if self.s.get(open + 1) != Some(&b'\n') {
            return None;
        }
        let body_start = open + 2;
        let rest = &self.s[body_start..];
        let end = rest.windows(2).position(|w| w == b"\n]")? + body_start;
        if !self.parallel || end - body_start < MIN_PARALLEL_BYTES {
            return None;
        }
        let body = &self.text[body_start..end];
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        if threads < 2 {
            return None;
        }
        // Split at line ends near equal shares of the bytes.
        let mut cuts = vec![0];
        for k in 1..threads {
            let at = body.len() * k / threads;
            let next = body[at..].find(",\n").map(|p| at + p + 2)?;
            if next > *cuts.last().unwrap() && next < body.len() {
                cuts.push(next);
            }
        }
        cuts.push(body.len());
        let parts: Vec<Option<Vec<Value>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = cuts
                .windows(2)
                .map(|w| {
                    let part = &body[w[0]..w[1]];
                    scope.spawn(move || {
                        let mut values = Vec::new();
                        for line in part.split(",\n") {
                            if line.is_empty() {
                                continue;
                            }
                            let mut p = Parser {
                                parallel: false,
                                text: line,
                                s: line.as_bytes(),
                                i: 0,
                            };
                            let v = p.value(depth + 1).ok()?;
                            if p.i != line.len() {
                                return None;
                            }
                            values.push(v);
                        }
                        Some(values)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().ok().flatten())
                .collect()
        });
        let mut items = Vec::new();
        for part in parts {
            items.extend(part?);
        }
        self.i = end + 2;
        Some(items)
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("nested too deeply".into());
        }
        match self.s.get(self.i) {
            Some(b'n') => self.literal("null", Value::Null),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(items) = self.lines_in_parallel(depth) {
                    return Ok(Value::Array(items));
                }
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Value::Array(items));
                }
                loop {
                    self.ws();
                    items.push(self.value(depth + 1)?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Value::Array(items));
                        }
                        _ => return self.err(),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut object = Object::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Value::Object(object));
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return self.err();
                    }
                    let key = self.key()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return self.err();
                    }
                    self.i += 1;
                    self.ws();
                    let v = self.value(depth + 1)?;
                    object.insert(key, v);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Value::Object(object));
                        }
                        _ => return self.err(),
                    }
                }
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => self.err(),
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        if self.s.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        let digits = |p: &mut Self| {
            let from = p.i;
            while p.s.get(p.i).is_some_and(u8::is_ascii_digit) {
                p.i += 1;
            }
            p.i > from
        };
        if self.s.get(self.i) == Some(&b'0') {
            self.i += 1;
        } else if !digits(self) {
            return self.err();
        }
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            if !digits(self) {
                return self.err();
            }
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !digits(self) {
                return self.err();
            }
        }
        let text = &self.text[start..self.i];
        text.parse::<f64>()
            .map(Value::Number)
            .map_err(|_| format!("bad number at {start}"))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).ok_or("bad escape")?;
        let h = std::str::from_utf8(h).map_err(|_| "bad escape")?;
        let n = u32::from_str_radix(h, 16).map_err(|_| "bad escape")?;
        self.i += 4;
        Ok(n)
    }

    /// An object's key: a save's own names (`uid`, `origin`, the
    /// components...) are shared, not allocated once per building.
    fn key(&mut self) -> Result<Key, String> {
        let start = self.i + 1;
        let mut end = start;
        while self
            .s
            .get(end)
            .is_some_and(|&b| b != b'"' && b != b'\\' && b >= 0x20)
        {
            end += 1;
        }
        if self.s.get(end) == Some(&b'"')
            && let Some(name) = self.text.get(start..end)
            && let Some(known) = known_key(name)
        {
            self.i = end + 1;
            return Ok(Key::Borrowed(known));
        }
        self.string().map(Key::Owned)
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let start = self.i;
            while self
                .s
                .get(self.i)
                .is_some_and(|&b| b != b'"' && b != b'\\' && b >= 0x20)
            {
                self.i += 1;
            }
            out.push_str(self.text.get(start..self.i).ok_or("not UTF-8")?);
            match self.s.get(self.i) {
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = *self.s.get(self.i).ok_or("unterminated string")?;
                    self.i += 1;
                    match c {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&hi)
                                && self.s[self.i..].starts_with(b"\\u")
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                0x10000 + ((hi - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff)
                            } else {
                                hi
                            };
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(format!("bad escape at {}", self.i - 1)),
                    }
                }
                _ => return Err("unterminated string".into()),
            }
        }
    }
}

/// The names a dump uses for its objects' keys.
fn known_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "x" => "x",
        "y" => "y",
        "uid" => "uid",
        "components" => "components",
        "StaticMapEntity" => "StaticMapEntity",
        "origin" => "origin",
        "rotation" => "rotation",
        "originalRotation" => "originalRotation",
        "code" => "code",
        "$" => "$",
        "data" => "data",
        "slots" => "slots",
        "ItemEjector" => "ItemEjector",
        "item" => "item",
        "progress" => "progress",
        "entityPath" => "entityPath",
        "items" => "items",
        "spacingToFirstItem" => "spacingToFirstItem",
        "UndergroundBelt" => "UndergroundBelt",
        "pendingItems" => "pendingItems",
        "ItemProcessor" => "ItemProcessor",
        "nextOutputSlot" => "nextOutputSlot",
        "value" => "value",
        "WiredPins" => "WiredPins",
        "Miner" => "Miner",
        "lastMiningTime" => "lastMiningTime",
        "itemChainBuffer" => "itemChainBuffer",
        "Storage" => "Storage",
        "storedCount" => "storedCount",
        "storedItem" => "storedItem",
        "ConstantSignal" => "ConstantSignal",
        "signal" => "signal",
        "Lever" => "Lever",
        "toggled" => "toggled",
        "BeltReader" => "BeltReader",
        "lastItem" => "lastItem",
        "Filter" => "Filter",
        "pendingItemsToLeaveThrough" => "pendingItemsToLeaveThrough",
        "pendingItemsToReject" => "pendingItemsToReject",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_a_value_to_a_line_reads_the_same_split_between_threads() {
        // Long enough to be split; lines with strings, nesting and commas.
        let line =
            r#"{"uid":12345,"components":{"x":[1,2.5,{"$":"shape","data":"CuCu,--"}],"s":"a, b"}}"#;
        let n = (MIN_PARALLEL_BYTES / line.len()) * 2;
        let body = vec![line; n].join(",\n");
        let text = format!("{{\"a\": [\n{body}\n],\n\"b\": 1}}");
        let parsed = parse(&text).unwrap();
        let mut sequential = Parser {
            parallel: true,
            text: &text,
            s: text.as_bytes(),
            i: 0,
        };
        sequential.parallel = false;
        assert_eq!(parsed, sequential.value(0).unwrap());
        let Value::Object(o) = &parsed else { panic!() };
        let Some(Value::Array(items)) = o.get("a") else {
            panic!()
        };
        assert_eq!(items.len(), n);
        // A value over two lines makes the whole list read in one go.
        let text = format!("[\n{body},\n[1,\n2],\n{line}\n]");
        let Value::Array(items) = parse(&text).unwrap() else {
            panic!()
        };
        assert_eq!(items.len(), n + 2);
        assert_eq!(items[n], Value::Array(vec![1.0.into(), 2.0.into()]));
        // A broken line is still an error.
        assert!(parse(&format!("[\n{body},\n{{\"x\":\n]")).is_err());
    }

    #[test]
    fn round_trips_like_js() {
        let text = r#"{"a":[1,2.5,-3e-7,true,null],"b":"x\"\né😀","1":{}}"#;
        let v = parse(text).unwrap();
        let o = v.as_object().unwrap();
        // JS puts array-index keys first.
        assert_eq!(o.keys().next(), Some("1"));
        assert_eq!(o.get("b").unwrap().as_str(), Some("x\"\né😀"));
        assert_eq!(
            stringify(&v),
            r#"{"1":{},"a":[1,2.5,-3e-7,true,null],"b":"x\"\né😀"}"#
        );
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(0.1), "0.1");
        assert_eq!(number_to_string(-42.0), "-42");
        assert!(parse("[1,]").is_err());
        assert!(parse("01").is_err());
        assert!(parse("{\"a\" 1}").is_err());
    }

    /// The fast number writer writes what plain float formatting wrote.
    #[test]
    fn numbers_are_written_as_before() {
        fn reference(n: f64) -> String {
            if !n.is_finite() {
                return "null".into();
            }
            if n == 0.0 {
                return "0".into();
            }
            if n.fract() == 0.0 && n.abs() < 1e21 {
                return format!("{n:.0}");
            }
            if (1e-6..1e21).contains(&n.abs()) {
                return format!("{n}");
            }
            let s = format!("{n:e}");
            match s.split_once('e') {
                Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
                _ => s,
            }
        }
        let mut cases = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            9.0,
            10.0,
            0.5,
            -2.25,
            1e-6,
            9.99e-7,
            1e20,
            1e21,
            123456789.0,
            SAFE_INTEGER,
            SAFE_INTEGER - 1.0,
            -SAFE_INTEGER + 1.0,
            SAFE_INTEGER * 4.0,
            f64::MAX,
            f64::MIN_POSITIVE,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for i in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            cases.push(f64::from_bits(x));
            cases.push((x % 4_000_000) as f64 - 2_000_000.0);
            cases.push(((x % 1_000_000) as f64 / 10_000.0) * if i % 2 == 0 { 1.0 } else { -1.0 });
            cases.push(((x % 20_000_000_000_000) as f64 / 10_000.0).round() / 10_000.0);
            cases.push((x % 100_000_000_000_000) as f64 / 10_000.0 - 5e9);
            cases.push((x % 1000) as f64 / 1000.0 + (x % 7) as f64 * 1e8);
        }
        for n in cases {
            assert_eq!(number_to_string(n), reference(n), "{n:?}");
        }
    }
}
