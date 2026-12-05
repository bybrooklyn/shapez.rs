//! MessagePack exactly as upstream writes and reads it (`@msgpack/msgpack`
//! with default options, used by `ReadWriteProxy` for savegames).
//!
//! Encoding: safe integers (`Number.isSafeInteger`, which includes -0) take
//! the smallest integer encoding; every other number is a float64. Strings
//! take the smallest of fixstr/str8/str16/str32, arrays and maps the
//! smallest header. So a dump encodes to the same bytes upstream produces.
//!
//! Decoding accepts everything the JS decoder turns into plain data (both
//! integer widths, float32 and float64, all string, array and map sizes) and
//! refuses the rest: binary and extension types (no savegame contains them),
//! map keys other than strings and numbers, the key `__proto__` (the JS
//! decoder refuses it too), trailing bytes, nesting deeper than
//! [`MAX_DEPTH`], and lengths longer than the input. Nothing is allocated
//! beyond what the input's own length can pay for, so a hostile file can't
//! exhaust memory.

use std::collections::HashSet;
use std::fmt;

use super::value::{Object, Value};

/// How deeply arrays and maps may nest. Upstream savegames nest about eight
/// levels; anything near this limit is not a savegame.
pub const MAX_DEPTH: usize = 128;

/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Why bytes could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    /// Byte offset of the problem.
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "msgpack: {} (at byte {})", self.message, self.offset)
    }
}

impl std::error::Error for DecodeError {}

// ------------------------------------------------------------------ encode

/// Encodes `value` the way `@msgpack/msgpack`'s `encode()` does.
pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

fn encode_into(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(0xc0),
        Value::Bool(false) => out.push(0xc2),
        Value::Bool(true) => out.push(0xc3),
        Value::Number(n) => encode_number(*n, out),
        Value::String(s) => encode_str(s, out),
        Value::Array(items) => {
            let len = items.len();
            if len < 16 {
                out.push(0x90 | len as u8);
            } else if len < 0x1_0000 {
                out.push(0xdc);
                out.extend_from_slice(&(len as u16).to_be_bytes());
            } else {
                out.push(0xdd);
                out.extend_from_slice(&(len as u32).to_be_bytes());
            }
            for item in items {
                encode_into(item, out);
            }
        }
        Value::Object(object) => {
            let len = object.len();
            if len < 16 {
                out.push(0x80 | len as u8);
            } else if len < 0x1_0000 {
                out.push(0xde);
                out.extend_from_slice(&(len as u16).to_be_bytes());
            } else {
                out.push(0xdf);
                out.extend_from_slice(&(len as u32).to_be_bytes());
            }
            for (key, item) in object.iter() {
                encode_str(key, out);
                encode_into(item, out);
            }
        }
    }
}

fn encode_number(n: f64, out: &mut Vec<u8>) {
    if n.fract() == 0.0 && n.abs() <= MAX_SAFE_INTEGER {
        // Number.isSafeInteger: -0 counts, and `-0 >= 0` holds.
        if n >= 0.0 {
            let u = n as u64;
            if u < 0x80 {
                out.push(u as u8);
            } else if u < 0x100 {
                out.push(0xcc);
                out.push(u as u8);
            } else if u < 0x1_0000 {
                out.push(0xcd);
                out.extend_from_slice(&(u as u16).to_be_bytes());
            } else if u < 0x1_0000_0000 {
                out.push(0xce);
                out.extend_from_slice(&(u as u32).to_be_bytes());
            } else {
                out.push(0xcf);
                out.extend_from_slice(&u.to_be_bytes());
            }
        } else {
            let i = n as i64;
            if i >= -0x20 {
                out.push(i as i8 as u8);
            } else if i >= -0x80 {
                out.push(0xd0);
                out.push(i as i8 as u8);
            } else if i >= -0x8000 {
                out.push(0xd1);
                out.extend_from_slice(&(i as i16).to_be_bytes());
            } else if i >= -0x8000_0000 {
                out.push(0xd2);
                out.extend_from_slice(&(i as i32).to_be_bytes());
            } else {
                out.push(0xd3);
                out.extend_from_slice(&i.to_be_bytes());
            }
        }
    } else {
        out.push(0xcb);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

fn encode_str(s: &str, out: &mut Vec<u8>) {
    let len = s.len();
    if len < 32 {
        out.push(0xa0 | len as u8);
    } else if len < 0x100 {
        out.push(0xd9);
        out.push(len as u8);
    } else if len < 0x1_0000 {
        out.push(0xda);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0xdb);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
    out.extend_from_slice(s.as_bytes());
}

// ------------------------------------------------------------------ decode

/// Decodes one complete value; trailing bytes are an error.
pub fn decode(bytes: &[u8]) -> Result<Value, DecodeError> {
    let mut decoder = Decoder { bytes, pos: 0 };
    let value = decoder.value(0)?;
    if decoder.pos != bytes.len() {
        return Err(decoder.error("trailing bytes after the value"));
    }
    Ok(value)
}

struct Decoder<'a> {
    bytes: &'a [u8],
    pos: usize,
}

enum Key {
    Text(String),
    Number(f64),
}

impl Decoder<'_> {
    fn error(&self, message: impl Into<String>) -> DecodeError {
        DecodeError {
            offset: self.pos,
            message: message.into(),
        }
    }

    fn take(&mut self, n: usize) -> Result<&[u8], DecodeError> {
        if self.bytes.len() - self.pos < n {
            return Err(self.error("unexpected end of input"));
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    fn len(&mut self, width: usize) -> Result<usize, DecodeError> {
        Ok(match width {
            1 => self.array::<1>()?[0] as usize,
            2 => u16::from_be_bytes(self.array()?) as usize,
            _ => u32::from_be_bytes(self.array()?) as usize,
        })
    }

    fn string(&mut self, len: usize) -> Result<String, DecodeError> {
        let bytes = self.take(len)?;
        // TextDecoder (non-fatal): invalid sequences become U+FFFD.
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Value, DecodeError> {
        let tag = self.array::<1>()?[0];
        Ok(match tag {
            0x00..=0x7f => Value::Number(f64::from(tag)),
            0x80..=0x8f => self.map((tag & 0x0f) as usize, depth)?,
            0x90..=0x9f => self.seq((tag & 0x0f) as usize, depth)?,
            0xa0..=0xbf => Value::String(self.string((tag & 0x1f) as usize)?),
            0xc0 => Value::Null,
            0xc2 => Value::Bool(false),
            0xc3 => Value::Bool(true),
            0xca => Value::Number(f64::from(f32::from_be_bytes(self.array()?))),
            0xcb => Value::Number(f64::from_be_bytes(self.array()?)),
            0xcc => Value::Number(f64::from(self.array::<1>()?[0])),
            0xcd => Value::Number(f64::from(u16::from_be_bytes(self.array()?))),
            0xce => Value::Number(f64::from(u32::from_be_bytes(self.array()?))),
            // high * 2^32 + low in doubles: one rounding, same as `as f64`.
            0xcf => Value::Number(u64::from_be_bytes(self.array()?) as f64),
            0xd0 => Value::Number(f64::from(i8::from_be_bytes(self.array()?))),
            0xd1 => Value::Number(f64::from(i16::from_be_bytes(self.array()?))),
            0xd2 => Value::Number(f64::from(i32::from_be_bytes(self.array()?))),
            0xd3 => Value::Number(i64::from_be_bytes(self.array()?) as f64),
            0xd9 => {
                let len = self.len(1)?;
                Value::String(self.string(len)?)
            }
            0xda => {
                let len = self.len(2)?;
                Value::String(self.string(len)?)
            }
            0xdb => {
                let len = self.len(4)?;
                Value::String(self.string(len)?)
            }
            0xdc => {
                let len = self.len(2)?;
                self.seq(len, depth)?
            }
            0xdd => {
                let len = self.len(4)?;
                self.seq(len, depth)?
            }
            0xde => {
                let len = self.len(2)?;
                self.map(len, depth)?
            }
            0xdf => {
                let len = self.len(4)?;
                self.map(len, depth)?
            }
            0xe0..=0xff => Value::Number(f64::from(tag as i8)),
            0xc4..=0xc6 => {
                self.pos -= 1;
                return Err(self.error("binary data has no place in a savegame"));
            }
            0xc7..=0xc9 | 0xd4..=0xd8 => {
                self.pos -= 1;
                return Err(self.error("extension types have no place in a savegame"));
            }
            0xc1 => {
                self.pos -= 1;
                return Err(self.error("invalid type byte 0xc1"));
            }
        })
    }

    fn enter(&self, depth: usize, len: usize) -> Result<(), DecodeError> {
        if depth >= MAX_DEPTH {
            return Err(self.error(format!("nested deeper than {MAX_DEPTH} levels")));
        }
        // Every element takes at least one byte (two for map entries).
        if len > self.bytes.len() - self.pos {
            return Err(self.error("length is longer than the input"));
        }
        Ok(())
    }

    fn seq(&mut self, len: usize, depth: usize) -> Result<Value, DecodeError> {
        self.enter(depth, len)?;
        let mut items = Vec::with_capacity(len);
        for _ in 0..len {
            items.push(self.value(depth + 1)?);
        }
        Ok(Value::Array(items))
    }

    fn key(&mut self) -> Result<Key, DecodeError> {
        let at = self.pos;
        let tag = *self
            .bytes
            .get(at)
            .ok_or_else(|| self.error("unexpected end of input"))?;
        // Strings and numbers only (the JS decoder's mapKeyConverter).
        match tag {
            0xa0..=0xbf | 0xd9..=0xdb | 0x00..=0x7f | 0xe0..=0xff | 0xca..=0xd3 => {}
            _ => return Err(self.error("map key is neither a string nor a number")),
        }
        Ok(match self.value(MAX_DEPTH)? {
            Value::String(s) => Key::Text(s),
            Value::Number(n) => Key::Number(n),
            _ => unreachable!("tag checked above"),
        })
    }

    fn map(&mut self, len: usize, depth: usize) -> Result<Value, DecodeError> {
        self.enter(depth, len.saturating_mul(2))?;
        let mut object = Object::new();
        // Index for large maps, so duplicate keys stay cheap to find.
        let mut seen: HashSet<String> = HashSet::new();
        for _ in 0..len {
            let key_at = self.pos;
            let key = match self.key()? {
                Key::Text(s) => s,
                Key::Number(n) => js_number_to_string(n),
            };
            if key == "__proto__" {
                self.pos = key_at;
                return Err(self.error("the key __proto__ is not allowed"));
            }
            let value = self.value(depth + 1)?;
            if Object::is_array_index(&key) || seen.contains(&key) {
                object.insert(key, value);
            } else {
                seen.insert(key.clone());
                object.push_unchecked(key, value);
            }
        }
        Ok(Value::Object(object))
    }
}

/// `String(n)` for a number used as a property key. Integers print in
/// decimal; other numbers use Rust's shortest round-trip form, which matches
/// JS for the plain decimal range (keys outside it never occur in saves).
fn js_number_to_string(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if n.fract() == 0.0 && n.abs() < 1e21 {
        return format!("{n:.0}");
    }
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    format!("{n}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(n: f64) -> Vec<u8> {
        encode(&Value::Number(n))
    }

    #[test]
    fn numbers_take_the_smallest_encoding() {
        assert_eq!(num(0.0), [0x00]);
        assert_eq!(num(-0.0), [0x00]);
        assert_eq!(num(127.0), [0x7f]);
        assert_eq!(num(128.0), [0xcc, 0x80]);
        assert_eq!(num(255.0), [0xcc, 0xff]);
        assert_eq!(num(256.0), [0xcd, 0x01, 0x00]);
        assert_eq!(num(65536.0), [0xce, 0, 1, 0, 0]);
        assert_eq!(num(4294967296.0), [0xcf, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(num(-1.0), [0xff]);
        assert_eq!(num(-32.0), [0xe0]);
        assert_eq!(num(-33.0), [0xd0, 0xdf]);
        assert_eq!(num(-129.0), [0xd1, 0xff, 0x7f]);
        assert_eq!(num(-32769.0), [0xd2, 0xff, 0xff, 0x7f, 0xff]);
        assert_eq!(num(-2147483649.0)[0], 0xd3);
        assert_eq!(num(9007199254740991.0)[0], 0xcf);
        // Not safe integers: float64.
        assert_eq!(num(9007199254740992.0)[0], 0xcb);
        assert_eq!(num(0.5), [0xcb, 0x3f, 0xe0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(num(f64::NAN)[0], 0xcb);
    }

    #[test]
    fn strings_and_containers() {
        assert_eq!(encode(&Value::from("")), [0xa0]);
        assert_eq!(encode(&Value::from("a".repeat(31)))[0], 0xbf);
        assert_eq!(encode(&Value::from("a".repeat(32)))[..2], [0xd9, 32]);
        assert_eq!(encode(&Value::from("a".repeat(256)))[..3], [0xda, 1, 0]);
        assert_eq!(
            encode(&Value::from("a".repeat(65536)))[..5],
            [0xdb, 0, 1, 0, 0]
        );
        assert_eq!(encode(&Value::Array(vec![Value::Null; 15]))[0], 0x9f);
        assert_eq!(
            encode(&Value::Array(vec![Value::Null; 16]))[..3],
            [0xdc, 0, 16]
        );
        let big: Object = (0..16).map(|i| (format!("k{i}"), Value::Null)).collect();
        assert_eq!(encode(&Value::Object(big))[..3], [0xde, 0, 16]);
        assert_eq!(
            encode(&Value::Object(Object::new().with("a", Value::Bool(true)))),
            [0x81, 0xa1, b'a', 0xc3]
        );
    }

    #[test]
    fn round_trip() {
        let value = Value::Object(
            Object::new()
                .with("n", Value::Number(-12.25))
                .with("s", Value::from("héllo"))
                .with(
                    "a",
                    Value::Array(vec![Value::Null, Value::Bool(false), Value::Number(1e300)]),
                )
                .with("o", Value::Object(Object::new())),
        );
        assert_eq!(decode(&encode(&value)).unwrap(), value);
    }

    #[test]
    fn decodes_every_integer_width() {
        let cases: &[(&[u8], f64)] = &[
            (&[0xcc, 0x05], 5.0),
            (&[0xcd, 0x00, 0x05], 5.0),
            (&[0xce, 0, 0, 0, 5], 5.0),
            (&[0xcf, 0, 0, 0, 0, 0, 0, 0, 5], 5.0),
            (&[0xd0, 0xfb], -5.0),
            (&[0xd1, 0xff, 0xfb], -5.0),
            (&[0xd2, 0xff, 0xff, 0xff, 0xfb], -5.0),
            (
                &[0xd3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfb],
                -5.0,
            ),
            (&[0xca, 0x3f, 0xc0, 0x00, 0x00], 1.5),
            (&[0xfb], -5.0),
        ];
        for (bytes, n) in cases {
            assert_eq!(decode(bytes).unwrap(), Value::Number(*n), "{bytes:x?}");
        }
    }

    #[test]
    fn duplicate_and_numeric_keys_behave_like_js() {
        // {"b": 1, 3: 2, "b": 3}: "3" sorts first, "b" keeps its place.
        let bytes = [0x83, 0xa1, b'b', 0x01, 0x03, 0x02, 0xa1, b'b', 0x03];
        let o = decode(&bytes).unwrap();
        let o = o.as_object().unwrap();
        assert_eq!(o.keys().collect::<Vec<_>>(), ["3", "b"]);
        assert_eq!(o.get("b"), Some(&Value::Number(3.0)));
    }

    #[test]
    fn refuses_hostile_input() {
        assert!(decode(&[]).is_err());
        assert!(decode(&[0xc0, 0xc0]).is_err()); // trailing
        assert!(decode(&[0xc4, 0x00]).is_err()); // bin
        assert!(decode(&[0xd4, 0x00, 0x00]).is_err()); // fixext
        assert!(decode(&[0xc1]).is_err());
        assert!(decode(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err()); // huge array
        assert!(decode(&[0xdf, 0xff, 0xff, 0xff, 0xff]).is_err()); // huge map
        assert!(decode(&[0xdb, 0xff, 0xff, 0xff, 0xff]).is_err()); // huge string
        assert!(decode(&[0x81, 0xc0, 0xc0]).is_err()); // nil key
        assert!(
            decode(&[
                0x81, 0xa9, b'_', b'_', b'p', b'r', b'o', b't', b'o', b'_', b'_', 0xc0
            ])
            .is_err()
        );
        let deep: Vec<u8> = std::iter::repeat_n(0x91, MAX_DEPTH + 1)
            .chain([0xc0])
            .collect();
        assert!(decode(&deep).is_err());
        let ok: Vec<u8> = std::iter::repeat_n(0x91, MAX_DEPTH - 1)
            .chain([0xc0])
            .collect();
        assert!(decode(&ok).is_ok());
    }
}
