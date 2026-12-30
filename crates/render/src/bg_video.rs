//! Upstream's main menu background video (`res/bg_render.webm`), as the
//! blurred JPEG frames `tools/assets/bg_render.sh` packs.

/// The packed frames, built in; in the browser build only the first, until
/// the rest has been fetched.
#[cfg(not(target_arch = "wasm32"))]
static PACK: &[u8] = include_bytes!("../res/bg_render.pack");
#[cfg(target_arch = "wasm32")]
static PACK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bg_first.pack"));

/// The video among the files the browser build fetches.
const NAME: &str = "res/bg_render.pack";

/// The first frame alone, as the browser build has it.
#[cfg(test)]
static FIRST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bg_first.pack"));

/// The frames of the video and when each shows.
#[derive(Debug, Clone)]
pub struct BgVideo {
    pack: &'static [u8],
    /// `(time in ms, byte range of its JPEG)`, in order.
    frames: Vec<(u32, std::ops::Range<usize>)>,
    /// The loop's length in ms.
    pub loop_ms: u32,
    /// The frames' size in pixels (a quarter of the video's).
    pub size: [u32; 2],
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

impl Default for BgVideo {
    fn default() -> Self {
        Self::new()
    }
}

impl BgVideo {
    /// The whole video if it's here, else its first frame.
    pub fn new() -> BgVideo {
        BgVideo::from_pack(crate::resources::fetched(NAME).unwrap_or(PACK))
    }

    /// The whole video, once it has been fetched, for a player that has
    /// only its first frame.
    pub fn rest(&self) -> Option<BgVideo> {
        if self.len() > 1 {
            return None;
        }
        crate::resources::fetched(NAME).map(BgVideo::from_pack)
    }

    fn from_pack(pack: &'static [u8]) -> BgVideo {
        assert_eq!(&pack[..4], b"SZBG", "bg_render.pack is not a frame pack");
        let count = u32_at(pack, 4) as usize;
        let size = [u32_at(pack, 8), u32_at(pack, 12)];
        let loop_ms = u32_at(pack, 16);
        let mut at = 20;
        let mut frames = Vec::with_capacity(count);
        for _ in 0..count {
            let t = u32_at(pack, at);
            let len = u32_at(pack, at + 4) as usize;
            frames.push((t, at + 8..at + 8 + len));
            at += 8 + len;
        }
        BgVideo {
            pack,
            frames,
            loop_ms,
            size,
        }
    }

    /// The video's natural size in pixels, which upstream lays out by.
    pub const NATURAL_SIZE: [f32; 2] = [1508.0, 940.0];

    /// The frame showing `t_ms` into playback (looping).
    pub fn frame_at(&self, t_ms: f64) -> usize {
        let t = (t_ms.max(0.0) as u64 % self.loop_ms.max(1) as u64) as u32;
        self.frames
            .partition_point(|(ft, _)| *ft <= t)
            .saturating_sub(1)
    }

    /// The JPEG bytes of frame `i`.
    pub fn jpeg(&self, i: usize) -> &'static [u8] {
        &self.pack[self.frames[i].1.clone()]
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;

    #[test]
    fn the_browsers_first_frame_is_the_videos() {
        let (all, first) = (BgVideo::new(), BgVideo::from_pack(FIRST));
        assert_eq!(first.len(), 1);
        assert_eq!((first.size, first.loop_ms), (all.size, all.loop_ms));
        assert_eq!(first.jpeg(0), all.jpeg(0));
        assert_eq!(first.frame_at(5000.0), 0);
    }

    #[test]
    fn frames_decode_and_loop() {
        let v = BgVideo::new();
        assert_eq!(v.len(), 188);
        assert_eq!(v.frame_at(0.0), 0);
        assert_eq!(v.frame_at(16.0), 0);
        assert_eq!(v.frame_at(17.0), 1);
        assert_eq!(v.frame_at(v.loop_ms as f64 - 1.0), 187);
        assert_eq!(v.frame_at(v.loop_ms as f64), 0);
        let img = Image::decode_jpeg_bytes(v.jpeg(100), "frame").unwrap();
        assert_eq!([img.width, img.height], v.size);
        assert!(img.data.chunks(4).all(|p| p[3] == 255));
    }
}
