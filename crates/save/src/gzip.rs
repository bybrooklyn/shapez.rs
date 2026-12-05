//! gzip (RFC 1952), as upstream's `CompressionStream("gzip")` writes and
//! `DecompressionStream("gzip")` reads it: one member, raw DEFLATE inside,
//! CRC-32 and length checked, nothing after it.

use std::fmt;

use miniz_oxide::deflate::compress_to_vec;

/// The largest decompressed size accepted (a guard against "zip bombs"; a
/// huge real factory is a few megabytes).
pub const MAX_DECOMPRESSED: usize = 256 * 1024 * 1024;

/// DEFLATE effort, 0–10 (6 is zlib's default, which browsers use).
const LEVEL: u8 = 6;

const FTEXT: u8 = 1;
const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GzipError {
    NotGzip,
    UnsupportedMethod(u8),
    ReservedFlags(u8),
    Truncated,
    Corrupt(String),
    TooLarge,
    ChecksumMismatch,
    LengthMismatch,
    TrailingData(usize),
}

impl fmt::Display for GzipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GzipError::NotGzip => write!(f, "not a gzip file"),
            GzipError::UnsupportedMethod(m) => write!(f, "unsupported compression method {m}"),
            GzipError::ReservedFlags(flags) => write!(f, "reserved gzip flags set ({flags:#x})"),
            GzipError::Truncated => write!(f, "the file ends too early"),
            GzipError::Corrupt(why) => write!(f, "corrupt compressed data ({why})"),
            GzipError::TooLarge => write!(
                f,
                "decompresses to more than {} MiB",
                MAX_DECOMPRESSED / (1024 * 1024)
            ),
            GzipError::ChecksumMismatch => write!(f, "CRC-32 doesn't match (corrupt file)"),
            GzipError::LengthMismatch => write!(f, "length doesn't match (corrupt file)"),
            GzipError::TrailingData(n) => write!(f, "{n} unexpected bytes after the data"),
        }
    }
}

impl std::error::Error for GzipError {}

/// CRC-32 (IEEE, reflected), as gzip uses.
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    let mut crc = !0u32;
    for &b in data {
        crc = TABLE[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Compresses `data` into a gzip member (no name, no timestamp).
pub fn compress(data: &[u8]) -> Vec<u8> {
    let deflated = compress_to_vec(data, LEVEL);
    let mut out = Vec::with_capacity(deflated.len() + 18);
    // ID1 ID2 CM FLG, MTIME (unset), XFL, OS (unknown)
    out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]);
    out.extend_from_slice(&deflated);
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Decompresses one gzip member.
pub fn decompress(file: &[u8]) -> Result<Vec<u8>, GzipError> {
    if file.len() < 2 || file[0] != 0x1f || file[1] != 0x8b {
        return Err(GzipError::NotGzip);
    }
    if file.len() < 10 {
        return Err(GzipError::Truncated);
    }
    if file[2] != 8 {
        return Err(GzipError::UnsupportedMethod(file[2]));
    }
    let flags = file[3];
    if flags & !(FTEXT | FHCRC | FEXTRA | FNAME | FCOMMENT) != 0 {
        return Err(GzipError::ReservedFlags(flags));
    }
    let mut at = 10;
    let need = |at: usize, n: usize| {
        if at + n > file.len() {
            Err(GzipError::Truncated)
        } else {
            Ok(at + n)
        }
    };
    if flags & FEXTRA != 0 {
        let end = need(at, 2)?;
        let len = usize::from(u16::from_le_bytes([file[at], file[at + 1]]));
        at = need(end, len)?;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            let zero = file[at..]
                .iter()
                .position(|&b| b == 0)
                .ok_or(GzipError::Truncated)?;
            at += zero + 1;
        }
    }
    if flags & FHCRC != 0 {
        let end = need(at, 2)?;
        let stored = u16::from_le_bytes([file[at], file[at + 1]]);
        if stored != crc32(&file[..at]) as u16 {
            return Err(GzipError::ChecksumMismatch);
        }
        at = end;
    }

    let (data, used) = inflate(&file[at..])?;
    at += used;
    let end = need(at, 8)?;
    let crc = u32::from_le_bytes(file[at..at + 4].try_into().expect("4 bytes"));
    let size = u32::from_le_bytes(file[at + 4..at + 8].try_into().expect("4 bytes"));
    if crc != crc32(&data) {
        return Err(GzipError::ChecksumMismatch);
    }
    if size != data.len() as u32 {
        return Err(GzipError::LengthMismatch);
    }
    if end != file.len() {
        return Err(GzipError::TrailingData(file.len() - end));
    }
    Ok(data)
}

/// Inflates a raw DEFLATE stream at the start of `input`; returns the data
/// and how many input bytes the stream took.
fn inflate(input: &[u8]) -> Result<(Vec<u8>, usize), GzipError> {
    use miniz_oxide::inflate::TINFLStatus;
    use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

    let mut state = DecompressorOxide::new();
    let mut out = vec![0u8; input.len().saturating_mul(4).clamp(1024, MAX_DECOMPRESSED)];
    let (mut in_pos, mut out_pos) = (0, 0);
    loop {
        let (status, used, written) = decompress(
            &mut state,
            &input[in_pos..],
            &mut out,
            out_pos,
            inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        );
        in_pos += used;
        out_pos += written;
        match status {
            TINFLStatus::Done => {
                out.truncate(out_pos);
                return Ok((out, in_pos));
            }
            TINFLStatus::HasMoreOutput => {
                if out.len() >= MAX_DECOMPRESSED {
                    return Err(GzipError::TooLarge);
                }
                let grown = out.len().saturating_mul(2).min(MAX_DECOMPRESSED);
                out.resize(grown, 0);
            }
            TINFLStatus::NeedsMoreInput | TINFLStatus::FailedCannotMakeProgress => {
                return Err(GzipError::Truncated);
            }
            other => return Err(GzipError::Corrupt(format!("{other:?}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn round_trip() {
        for data in [&b""[..], b"a", &[7u8; 100_000], b"shapez shapez shapez"] {
            assert_eq!(decompress(&compress(data)).unwrap(), data);
        }
    }

    #[test]
    fn reads_header_fields_and_refuses_damage() {
        let mut file = compress(b"hello");
        // Add a name ("x\0") to the header.
        file[3] |= FNAME;
        file.splice(10..10, *b"x\0");
        assert_eq!(decompress(&file).unwrap(), b"hello");

        let good = compress(b"hello hello");
        assert_eq!(
            decompress(&good[..good.len() - 1]),
            Err(GzipError::Truncated)
        );
        let mut extra = good.clone();
        extra.push(0);
        assert_eq!(decompress(&extra), Err(GzipError::TrailingData(1)));
        let mut bad_crc = good.clone();
        let n = bad_crc.len();
        bad_crc[n - 8] ^= 1;
        assert_eq!(decompress(&bad_crc), Err(GzipError::ChecksumMismatch));
        assert_eq!(decompress(b"PK\x03\x04"), Err(GzipError::NotGzip));
    }
}
