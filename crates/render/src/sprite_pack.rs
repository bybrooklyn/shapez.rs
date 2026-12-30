//! The atlas's static sprites, ready to pack: `res/sprites.pack`, one
//! lossless picture of every sprite at the size and in the (premultiplied)
//! pixels the atlas holds, made by `tools/assets/sprites.sh` from CE's
//! files. The game would otherwise decode 270 PNGs at twice the size and
//! shrink them on every start, and the browser would download them.
//!
//! The pack: "SZSP", a u32 count, then per sprite (in the order the atlas
//! packs them) a u8 key length and the key, its place and size in the
//! picture as u16 x, y, w, h, and a u8 for [`Sprite::lq`]; then the
//! picture, a lossless WebP. All little endian.

use crate::image::Image;

/// The pack, built in.
static PACK: &[u8] = include_bytes!("../res/sprites.pack");
const MAGIC: &[u8; 4] = b"SZSP";

/// One static sprite, at its packed size.
#[derive(Debug, Clone)]
pub struct Sprite {
    /// Its atlas key, e.g. `buildings/cutter`.
    pub key: String,
    /// How much smaller CE's 0.25 atlas has it (0: not in that atlas).
    pub lq: u32,
    pub image: Image,
}

/// Every built-in sprite, in the atlas's packing order.
pub fn built_in() -> Result<Pack, String> {
    unpack(PACK)
}

/// The sprites of a pack, cut out of its picture one at a time as they are
/// asked for (they'd take as much memory as the picture again all at once).
#[derive(Debug)]
pub struct Pack {
    sheet: Image,
    places: std::vec::IntoIter<Place>,
}

#[derive(Debug)]
struct Place {
    key: String,
    /// x, y, w, h in the picture.
    at: [u32; 4],
    lq: u32,
}

impl Iterator for Pack {
    type Item = Sprite;

    fn next(&mut self) -> Option<Sprite> {
        let place = self.places.next()?;
        let [x, y, w, h] = place.at;
        let stride = self.sheet.width as usize * 4;
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let at = row as usize * stride + x as usize * 4;
            data.extend_from_slice(&self.sheet.data[at..at + w as usize * 4]);
        }
        Some(Sprite {
            key: place.key,
            lq: place.lq,
            image: Image {
                width: w,
                height: h,
                data,
            },
        })
    }
}

/// The sprites a pack holds.
pub fn unpack(pack: &[u8]) -> Result<Pack, String> {
    let short = || "sprites.pack is cut short".to_string();
    let rest = pack
        .strip_prefix(MAGIC)
        .ok_or("sprites.pack is not a sprite pack")?;
    let (count, mut rest) = rest.split_first_chunk::<4>().ok_or_else(short)?;
    let mut places = Vec::new();
    for _ in 0..u32::from_le_bytes(*count) {
        let (&n, r) = rest.split_first().ok_or_else(short)?;
        let (key, r) = r.split_at_checked(n as usize).ok_or_else(short)?;
        let (at, r) = r.split_first_chunk::<9>().ok_or_else(short)?;
        let n = |i: usize| u32::from(u16::from_le_bytes([at[i], at[i + 1]]));
        places.push(Place {
            key: std::str::from_utf8(key)
                .map_err(|e| e.to_string())?
                .to_string(),
            at: [n(0), n(2), n(4), n(6)],
            lq: u32::from(at[8]),
        });
        rest = r;
    }
    let sheet = Image::decode_webp_bytes(rest)?;
    for Place { key, at, .. } in &places {
        if at[0] + at[2] > sheet.width || at[1] + at[3] > sheet.height {
            return Err(format!("{key} is outside sprites.pack's picture"));
        }
    }
    Ok(Pack {
        sheet,
        places: places.into_iter(),
    })
}

/// Lays `sprites` out in one picture, `width` pixels wide: the pack's head
/// (everything before the picture) and the picture, for
/// `examples/sprite_sheet.rs`.
pub fn lay_out(sprites: &[Sprite], width: u32) -> (Vec<u8>, Image) {
    let mut head = MAGIC.to_vec();
    head.extend((sprites.len() as u32).to_le_bytes());
    let (mut x, mut y, mut row) = (0, 0, 0);
    let mut places = Vec::new();
    for s in sprites {
        let (w, h) = (s.image.width, s.image.height);
        assert!(w <= width, "{} is wider than the picture", s.key);
        if x + w > width {
            (x, y, row) = (0, y + row, 0);
        }
        places.push((x, y));
        head.push(s.key.len() as u8);
        head.extend(s.key.as_bytes());
        for v in [x, y, w, h] {
            head.extend((v as u16).to_le_bytes());
        }
        head.push(s.lq as u8);
        x += w;
        row = row.max(h);
    }
    let mut sheet = Image::new(width, y + row);
    for (s, (x, y)) in sprites.iter().zip(places) {
        sheet.blit(&s.image, x, y);
    }
    (head, sheet)
}
