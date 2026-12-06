//! CPU images: premultiplied RGBA8, loaded from PNG files and downscaled
//! with a box filter for mipmaps.

use std::path::Path;

/// A premultiplied-alpha RGBA8 image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row-major, premultiplied alpha.
    pub data: Vec<u8>,
}

/// Why an image couldn't be loaded.
#[derive(Debug)]
pub struct ImageError {
    pub path: String,
    pub message: String,
}

impl core::fmt::Display for ImageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl std::error::Error for ImageError {}

impl Image {
    /// A transparent image.
    pub fn new(width: u32, height: u32) -> Image {
        Image {
            width,
            height,
            data: vec![0; (width * height * 4) as usize],
        }
    }

    /// An image filled with one premultiplied color.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Image {
        let mut image = Image::new(width, height);
        for px in image.data.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&rgba);
        }
        image
    }

    /// Loads a PNG and converts it to premultiplied RGBA8.
    pub fn load_png(path: &Path) -> Result<Image, ImageError> {
        let err = |message: String| ImageError {
            path: path.display().to_string(),
            message,
        };
        let file = std::fs::File::open(path).map_err(|e| err(e.to_string()))?;
        Image::decode_png(std::io::BufReader::new(file)).map_err(err)
    }

    /// Decodes PNG bytes (any color type and bit depth png supports).
    pub fn decode_png<R: std::io::BufRead + std::io::Seek>(reader: R) -> Result<Image, String> {
        let mut decoder = png::Decoder::new(reader);
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| "image too large".to_string())?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width, info.height);
        let src = &buf[..info.buffer_size()];
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        match info.color_type {
            png::ColorType::Rgba => {
                for px in src.as_chunks::<4>().0 {
                    data.extend_from_slice(&premultiply(px[0], px[1], px[2], px[3]));
                }
            }
            png::ColorType::Rgb => {
                for px in src.as_chunks::<3>().0 {
                    data.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for px in src.as_chunks::<2>().0 {
                    data.extend_from_slice(&premultiply(px[0], px[0], px[0], px[1]));
                }
            }
            png::ColorType::Grayscale => {
                for &g in src {
                    data.extend_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::Indexed => return Err("indexed PNG was not expanded".into()),
        }
        Ok(Image {
            width: w,
            height: h,
            data,
        })
    }

    /// Writes the image (un-premultiplied) as an RGBA PNG.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("png header");
            let mut straight = self.data.clone();
            for px in straight.as_chunks_mut::<4>().0 {
                let a = px[3] as u32;
                if a != 0 && a != 255 {
                    for c in &mut px[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            writer.write_image_data(&straight).expect("png data");
        }
        out
    }

    /// Half the size (rounding up), each pixel the mean of up to four.
    pub fn half(&self) -> Image {
        let w = self.width.div_ceil(2).max(1);
        let h = self.height.div_ceil(2).max(1);
        let mut out = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 4];
                let mut n = 0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = (x * 2 + dx, y * 2 + dy);
                    if sx < self.width && sy < self.height {
                        let i = ((sy * self.width + sx) * 4) as usize;
                        for c in 0..4 {
                            sum[c] += self.data[i + c] as u32;
                        }
                        n += 1;
                    }
                }
                let o = ((y * w + x) * 4) as usize;
                for c in 0..4 {
                    out.data[o + c] = ((sum[c] + n / 2) / n) as u8;
                }
            }
        }
        out
    }

    /// Resizes by repeated halving and a final box filter, so large
    /// downscales don't alias. Only shrinks; enlarging uses nearest pixels.
    pub fn resized(&self, width: u32, height: u32) -> Image {
        let mut src = self.clone();
        while src.width >= width * 2 && src.height >= height * 2 {
            src = src.half();
        }
        if src.width == width && src.height == height {
            return src;
        }
        let mut out = Image::new(width, height);
        let sx = src.width as f64 / width as f64;
        let sy = src.height as f64 / height as f64;
        for y in 0..height {
            for x in 0..width {
                // Area average over the source footprint.
                let x0 = x as f64 * sx;
                let x1 = x0 + sx;
                let y0 = y as f64 * sy;
                let y1 = y0 + sy;
                let mut sum = [0f64; 4];
                let mut total = 0.0;
                let mut yy = y0.floor() as u32;
                while (yy as f64) < y1 && yy < src.height {
                    let wy = (y1.min(yy as f64 + 1.0) - y0.max(yy as f64)).max(0.0);
                    let mut xx = x0.floor() as u32;
                    while (xx as f64) < x1 && xx < src.width {
                        let wx = (x1.min(xx as f64 + 1.0) - x0.max(xx as f64)).max(0.0);
                        let i = ((yy * src.width + xx) * 4) as usize;
                        for c in 0..4 {
                            sum[c] += src.data[i + c] as f64 * wx * wy;
                        }
                        total += wx * wy;
                        xx += 1;
                    }
                    yy += 1;
                }
                let o = ((y * width + x) * 4) as usize;
                for c in 0..4 {
                    out.data[o + c] = (sum[c] / total.max(1e-9)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }

    /// Copies `src` into this image at `(x, y)` (clipped).
    pub fn blit(&mut self, src: &Image, x: u32, y: u32) {
        for row in 0..src.height {
            let dy = y + row;
            if dy >= self.height {
                break;
            }
            let w = src.width.min(self.width.saturating_sub(x));
            let s = (row * src.width * 4) as usize;
            let d = ((dy * self.width + x) * 4) as usize;
            self.data[d..d + (w * 4) as usize].copy_from_slice(&src.data[s..s + (w * 4) as usize]);
        }
    }

    /// The premultiplied pixel at `(x, y)`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

/// Straight to premultiplied alpha, rounding like canvas does.
pub fn premultiply(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
    let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    [m(r), m(g), m(b), a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages() {
        let mut image = Image::new(2, 2);
        image.data = vec![
            255, 0, 0, 255, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(image.half().data, vec![64, 0, 0, 64]);
    }

    #[test]
    fn png_round_trip() {
        let mut image = Image::new(3, 2);
        image.data[0..4].copy_from_slice(&[10, 20, 30, 255]);
        image.data[4..8].copy_from_slice(&premultiply(200, 100, 50, 128));
        let back = Image::decode_png(std::io::Cursor::new(image.to_png())).unwrap();
        assert_eq!(back.data[0..4], [10, 20, 30, 255]);
        let p = &back.data[4..8];
        assert_eq!(p[3], 128);
        assert!((p[0] as i32 - 100).abs() <= 1);
    }
}
