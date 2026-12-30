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

    /// A PNG file's width and height, from its header.
    pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
        let field = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        (bytes.get(12..16)? == b"IHDR").then_some((field(16)?, field(20)?))
    }

    /// Decodes PNG file bytes; `name` is for errors.
    pub fn decode_png_bytes(bytes: &[u8], name: &str) -> Result<Image, ImageError> {
        Image::decode_png(std::io::Cursor::new(bytes)).map_err(|message| ImageError {
            path: name.to_string(),
            message,
        })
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

    /// Decodes a JPEG (opaque, so premultiplied is plain RGB).
    pub fn decode_jpeg_bytes(bytes: &[u8], name: &str) -> Result<Image, ImageError> {
        use zune_jpeg::JpegDecoder;
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;
        let err = |message: String| ImageError {
            path: name.to_string(),
            message,
        };
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let data = decoder.decode().map_err(|e| err(format!("{e:?}")))?;
        let (w, h) = decoder.dimensions().ok_or_else(|| err("no size".into()))?;
        Ok(Image {
            width: w as u32,
            height: h as u32,
            data,
        })
    }

    /// Decodes a WebP file whose pixels are premultiplied already
    /// (`res/sprites.pack`'s picture).
    pub fn decode_webp_bytes(bytes: &[u8]) -> Result<Image, String> {
        let mut decoder =
            image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let (width, height) = decoder.dimensions();
        if !decoder.has_alpha() {
            return Err("the picture has no alpha".into());
        }
        let mut data = vec![0; width as usize * height as usize * 4];
        decoder.read_image(&mut data).map_err(|e| e.to_string())?;
        Ok(Image {
            width,
            height,
            data,
        })
    }

    /// Renders an SVG at `width` x `height` pixels, stretched like an
    /// `<img>` with both sizes set (`preserveAspectRatio` aside).
    pub fn render_svg(
        bytes: &[u8],
        name: &str,
        width: u32,
        height: u32,
    ) -> Result<Image, ImageError> {
        let err = |message: String| ImageError {
            path: name.to_string(),
            message,
        };
        let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default())
            .map_err(|e| err(e.to_string()))?;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1))
            .ok_or_else(|| err("empty size".into()))?;
        let size = tree.size();
        let transform = resvg::tiny_skia::Transform::from_scale(
            width as f32 / size.width(),
            height as f32 / size.height(),
        );
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        // tiny-skia keeps premultiplied RGBA8, as Image does.
        Ok(Image {
            width: width.max(1),
            height: height.max(1),
            data: pixmap.take(),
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
        let (sw, sh) = (self.width as usize, self.height as usize);
        if sw == 0 || sh == 0 {
            return out;
        }
        let row = |y: usize| &self.data[y * sw * 4..][..sw * 4];
        for (y, to) in out.data.chunks_exact_mut(w as usize * 4).enumerate() {
            let top = row(2 * y);
            // Pixels with four under them, a row at a time (the compiler
            // does several at once).
            let whole = if 2 * y + 1 < sh {
                let bottom = row(2 * y + 1);
                for ((o, t), b) in to
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(top.as_chunks::<8>().0)
                    .zip(bottom.as_chunks::<8>().0)
                {
                    for c in 0..4 {
                        let sum = u16::from(t[c])
                            + u16::from(t[c + 4])
                            + u16::from(b[c])
                            + u16::from(b[c + 4]);
                        o[c] = ((sum + 2) / 4) as u8;
                    }
                }
                sw / 2
            } else {
                0
            };
            // The last column or row of an odd size: two, or one.
            for x in whole..w as usize {
                let mut sum = [0u32; 4];
                let mut n = 0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = (x * 2 + dx, y * 2 + dy);
                    if sx < sw && sy < sh {
                        for (s, v) in sum.iter_mut().zip(&row(sy)[sx * 4..][..4]) {
                            *s += u32::from(*v);
                        }
                        n += 1;
                    }
                }
                for c in 0..4 {
                    to[x * 4 + c] = ((sum[c] + n / 2) / n) as u8;
                }
            }
        }
        out
    }

    /// Enlarges with bilinear filtering (pixel centers aligned, edges
    /// clamped), as a GPU samples a smaller texture drawn larger.
    pub fn upscaled_bilinear(&self, width: u32, height: u32) -> Image {
        let mut out = Image::new(width, height);
        let sx = self.width as f32 / width as f32;
        let sy = self.height as f32 / height as f32;
        let px = |x: u32, y: u32| {
            let i = ((y * self.width + x) * 4) as usize;
            [
                self.data[i] as f32,
                self.data[i + 1] as f32,
                self.data[i + 2] as f32,
                self.data[i + 3] as f32,
            ]
        };
        for y in 0..height {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (self.height - 1) as f32);
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(self.height - 1);
            let ty = fy - y0 as f32;
            for x in 0..width {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (self.width - 1) as f32);
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(self.width - 1);
                let tx = fx - x0 as f32;
                let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
                let o = ((y * width + x) * 4) as usize;
                for k in 0..4 {
                    let top = a[k] + (b[k] - a[k]) * tx;
                    let bottom = c[k] + (d[k] - c[k]) * tx;
                    out.data[o + k] = (top + (bottom - top) * ty).round() as u8;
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
        // Area average over each pixel's footprint in the source: the
        // columns it covers, with how much of each.
        let footprints = |n: u32, scale: f64, limit: u32| {
            let mut spans = Vec::with_capacity(n as usize);
            let mut covered = Vec::new();
            for i in 0..n {
                let from = i as f64 * scale;
                let to = from + scale;
                let start = covered.len();
                let mut at = from.floor() as u32;
                while (at as f64) < to && at < limit {
                    covered.push((at, (to.min(at as f64 + 1.0) - from.max(at as f64)).max(0.0)));
                    at += 1;
                }
                spans.push(start..covered.len());
            }
            (spans, covered)
        };
        let (columns, across) = footprints(width, sx, src.width);
        let (rows, down) = footprints(height, sy, src.height);
        let stride = src.width as usize * 4;
        let out_stride = width as usize * 4;
        for (i, row) in rows.iter().enumerate() {
            // Enlarging, most rows lie within one row of the source, the
            // same one as the row above: they're the same.
            if i > 0
                && row.len() == 1
                && rows[i - 1].len() == 1
                && down[row.start].0 == down[rows[i - 1].start].0
            {
                out.data
                    .copy_within((i - 1) * out_stride..i * out_stride, i * out_stride);
                continue;
            }
            let to = &mut out.data[i * out_stride..][..out_stride];
            for (span, o) in columns.iter().zip(to.as_chunks_mut::<4>().0) {
                let mut sum = [0f64; 4];
                let mut total = 0.0;
                for &(yy, wy) in &down[row.clone()] {
                    let line = &src.data[yy as usize * stride..][..stride];
                    for &(xx, wx) in &across[span.clone()] {
                        let px = &line[xx as usize * 4..][..4];
                        for c in 0..4 {
                            sum[c] += px[c] as f64 * wx * wy;
                        }
                        total += wx * wy;
                    }
                }
                for c in 0..4 {
                    o[c] = (sum[c] / total.max(1e-9)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }

    /// The image as CSS `background: center / cover` draws it in a `size` x
    /// `size` box: scaled (smoothly, either way) until it fills the box,
    /// then cut to it, centered.
    pub fn cover(&self, size: u32) -> Image {
        let s = (size as f32 / self.width as f32).max(size as f32 / self.height as f32);
        let w = ((self.width as f32 * s).round() as u32).max(size);
        let h = ((self.height as f32 * s).round() as u32).max(size);
        let scaled = if w > self.width || h > self.height {
            self.upscaled_bilinear(w, h)
        } else {
            self.resized(w, h)
        };
        if w == size && h == size {
            return scaled;
        }
        let (x0, y0) = ((w - size) / 2, (h - size) / 2);
        let mut out = Image::new(size, size);
        for y in 0..size {
            let src = (((y0 + y) * w + x0) * 4) as usize;
            let dst = ((y * size) * 4) as usize;
            out.data[dst..dst + (size * 4) as usize]
                .copy_from_slice(&scaled.data[src..src + (size * 4) as usize]);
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

/// One frame of an animated GIF, composited, with how long it shows.
#[derive(Debug, Clone)]
pub struct GifFrame {
    pub image: Image,
    pub delay_ms: u32,
}

impl Image {
    /// Decodes every frame of a GIF, composited the way browsers show them
    /// (disposal methods honored), as premultiplied RGBA8. Delays under
    /// 20 ms become 100 ms, as in Chromium.
    pub fn load_gif(path: &Path) -> Result<Vec<GifFrame>, ImageError> {
        let bytes = std::fs::read(path).map_err(|e| ImageError {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        Image::decode_gif(&bytes, &path.display().to_string())
    }

    /// [`Image::load_gif`] from the file's bytes; `name` is for errors.
    pub fn decode_gif(bytes: &[u8], name: &str) -> Result<Vec<GifFrame>, ImageError> {
        let mut reader = GifReader::new(std::borrow::Cow::Owned(bytes.to_vec()), name)?;
        let mut frames = Vec::new();
        while let Some(frame) = reader.next_frame()? {
            frames.push(frame);
        }
        Ok(frames)
    }

    /// Clips the image to a rounded rectangle of corner `radius` pixels
    /// (`border-radius` with `overflow` clipping), anti-aliased.
    pub fn round_corners(&mut self, radius: f32) {
        let (w, h) = (self.width as f32, self.height as f32);
        // Only the four corner squares can be cut.
        let r = (radius.ceil() as u32 + 1).min(self.width).min(self.height);
        let xs = (0..r).chain(self.width.saturating_sub(r).max(r)..self.width);
        for x in xs {
            let ys = (0..r).chain(self.height.saturating_sub(r).max(r)..self.height);
            for y in ys {
                let cov =
                    rounded_rect_coverage(x as f32 + 0.5, y as f32 + 0.5, 0.0, 0.0, w, h, radius);
                if cov < 1.0 {
                    let i = ((y * self.width + x) * 4) as usize;
                    for c in &mut self.data[i..i + 4] {
                        *c = (*c as f32 * cov).round() as u8;
                    }
                }
            }
        }
    }

    /// The room [`Image::box_shadow`] leaves around its box.
    pub fn box_shadow_margin(spread: f32, blur: f32) -> f32 {
        (spread + 3.0 * (blur / 2.0).max(0.01)).ceil()
    }

    /// A CSS outer `box-shadow` mask in white for a `w` x `h` box with
    /// corner `radius`, `spread` and `blur` (all in pixels): the shadow
    /// shape blurred with a Gaussian of sigma `blur / 2`, cut out where the
    /// box itself is (outer shadows never show under their element). The
    /// box sits at `(margin, margin)`, where `margin` is the returned value.
    pub fn box_shadow(
        w: f32,
        h: f32,
        radius: f32,
        spread: f32,
        blur: f32,
        offset_y: f32,
    ) -> (Image, f32) {
        let sigma = (blur / 2.0).max(0.01);
        let margin = Image::box_shadow_margin(spread, blur);
        let iw = (w + 2.0 * margin).ceil() as usize;
        let ih = (h + 2.0 * margin).ceil() as usize;
        let mut mask = vec![0f32; iw * ih];
        for y in 0..ih {
            for x in 0..iw {
                mask[y * iw + x] = rounded_rect_coverage(
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    margin - spread,
                    margin - spread,
                    w + 2.0 * spread,
                    h + 2.0 * spread,
                    radius + spread,
                );
            }
        }
        let k = (3.0 * sigma).ceil() as i32;
        let kernel: Vec<f32> = (-k..=k)
            .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
            .collect();
        let sum: f32 = kernel.iter().sum();
        let kernel: Vec<f32> = kernel.iter().map(|v| v / sum).collect();
        // A tap at a time over whole rows, not a pixel at a time: each
        // pixel adds the same numbers in the same order, several at once.
        // Rows made from the same numbers as the row above (most of a big
        // box) are copied.
        let across = |src: &[f32]| {
            let mut out = vec![0f32; iw * ih];
            for y in 0..ih {
                let from = &src[y * iw..][..iw];
                if y > 0 && *from == src[(y - 1) * iw..][..iw] {
                    out.copy_within((y - 1) * iw..y * iw, y * iw);
                    continue;
                }
                let to = &mut out[y * iw..][..iw];
                for (j, kv) in kernel.iter().enumerate() {
                    // The pixels at the start whose tap is outside, and how
                    // far right the first of the others reads.
                    let o = j as i32 - k;
                    let (before, after) = ((-o).max(0) as usize, o.max(0) as usize);
                    for (t, f) in to.iter_mut().skip(before).zip(&from[after.min(iw)..]) {
                        *t += kv * f;
                    }
                }
            }
            out
        };
        let down = |src: &[f32]| {
            let mut out = vec![0f32; iw * ih];
            // How many rows in a row, up to each, are the same.
            let mut same = vec![1usize; ih];
            for y in 1..ih {
                if src[y * iw..][..iw] == src[(y - 1) * iw..][..iw] {
                    same[y] = same[y - 1] + 1;
                }
            }
            let k = k as usize;
            for y in 0..ih {
                // This row's taps and the last one's: 2k + 2 equal rows.
                if y > k && y + k < ih && same[y + k] >= 2 * k + 2 {
                    out.copy_within((y - 1) * iw..y * iw, y * iw);
                    continue;
                }
                let to = &mut out[y * iw..][..iw];
                for (j, kv) in kernel.iter().enumerate() {
                    let Some(row) = (y + j).checked_sub(k).filter(|r| *r < ih) else {
                        continue;
                    };
                    for (t, f) in to.iter_mut().zip(&src[row * iw..][..iw]) {
                        *t += kv * f;
                    }
                }
            }
            out
        };
        let blurred = down(&across(&mask));
        let mut image = Image::new(iw as u32, ih as u32);
        for y in 0..ih {
            for x in 0..iw {
                // CSS clips an outer shadow to outside the box itself,
                // which sits `offset_y` above the shadow.
                let inside = rounded_rect_coverage(
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    margin,
                    margin - offset_y,
                    w,
                    h,
                    radius,
                );
                let a = (blurred[y * iw + x] * (1.0 - inside) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let i = (y * iw + x) * 4;
                image.data[i..i + 4].fill(a);
            }
        }
        (image, margin)
    }
}

/// How much of the pixel centered at `(px, py)` a rounded rectangle
/// covers (a one-pixel linear ramp across its edge).
#[allow(clippy::too_many_arguments)]
fn rounded_rect_coverage(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    // With `r` at half the width, `x + w - r` can round a hair below
    // `x + r`, which `clamp` refuses.
    let cx = px.clamp(x + r, (x + w - r).max(x + r));
    let cy = py.clamp(y + r, (y + h - r).max(y + r));
    let (dx, dy) = (px - cx, py - cy);
    // Signed distance: negative inside.
    let d = if r > 0.0
        && (dx != 0.0 || dy != 0.0)
        && (px < x + r || px > x + w - r)
        && (py < y + r || py > y + h - r)
    {
        (dx * dx + dy * dy).sqrt() - r
    } else {
        (x - px).max(px - (x + w)).max(y - py).max(py - (y + h))
    };
    (0.5 - d).clamp(0.0, 1.0)
}

/// Straight to premultiplied alpha, rounding like canvas does.
pub fn premultiply(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
    let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    [m(r), m(g), m(b), a]
}

/// Reads an animated GIF one frame at a time, each composed onto the ones
/// before it as a browser does. (All the frames of the longest tutorial
/// animation at once are 159 MB.)
pub struct GifReader {
    decoder: gif::Decoder<std::io::Cursor<std::borrow::Cow<'static, [u8]>>>,
    name: String,
    /// The picture so far, straight alpha.
    canvas: Vec<u8>,
    any: bool,
}

impl GifReader {
    /// `name` is for errors.
    pub fn new(
        bytes: std::borrow::Cow<'static, [u8]>,
        name: &str,
    ) -> Result<GifReader, ImageError> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let decoder = options
            .read_info(std::io::Cursor::new(bytes))
            .map_err(|e| ImageError {
                path: name.to_string(),
                message: e.to_string(),
            })?;
        let size = decoder.width() as usize * decoder.height() as usize * 4;
        Ok(GifReader {
            decoder,
            name: name.to_string(),
            canvas: vec![0; size],
            any: false,
        })
    }

    /// The next frame, or `None` after the last.
    pub fn next_frame(&mut self) -> Result<Option<GifFrame>, ImageError> {
        let err = |message: String| ImageError {
            path: self.name.clone(),
            message,
        };
        let (w, h) = (self.decoder.width() as u32, self.decoder.height() as u32);
        let canvas = &mut self.canvas;
        let Some(frame) = self
            .decoder
            .read_next_frame()
            .map_err(|e| err(e.to_string()))?
        else {
            return if self.any {
                Ok(None)
            } else {
                Err(err("no frames".into()))
            };
        };
        self.any = true;
        let saved = (frame.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        let (fx, fy) = (frame.left as u32, frame.top as u32);
        let (fw, fh) = (frame.width as u32, frame.height as u32);
        for y in 0..fh {
            for x in 0..fw {
                let (cx, cy) = (fx + x, fy + y);
                if cx >= w || cy >= h {
                    continue;
                }
                let s = ((y * fw + x) * 4) as usize;
                if frame.buffer[s + 3] == 0 {
                    continue;
                }
                let d = ((cy * w + cx) * 4) as usize;
                canvas[d..d + 4].copy_from_slice(&frame.buffer[s..s + 4]);
            }
        }
        let mut image = Image::new(w, h);
        for (o, px) in image
            .data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(canvas.as_chunks::<4>().0)
        {
            *o = premultiply(px[0], px[1], px[2], px[3]);
        }
        let delay = frame.delay as u32 * 10;
        match frame.dispose {
            gif::DisposalMethod::Background => {
                for y in fy..(fy + fh).min(h) {
                    for x in fx..(fx + fw).min(w) {
                        let d = ((y * w + x) * 4) as usize;
                        canvas[d..d + 4].fill(0);
                    }
                }
            }
            gif::DisposalMethod::Previous => {
                if let Some(saved) = saved {
                    *canvas = saved;
                }
            }
            _ => {}
        }
        Ok(Some(GifFrame {
            image,
            delay_ms: if delay < 20 { 100 } else { delay },
        }))
    }
}

/// An animation's frames, each kept as the pixels that differ from the one
/// before: a tutorial's cursor moves over a picture that mostly stays. The
/// first is kept whole, for the loop's start.
#[derive(Default)]
pub struct Animation {
    /// The frame `shown` says, whole.
    current: Option<Image>,
    shown: usize,
    first: Option<Image>,
    /// The last frame added, whole, until [`Animation::finish`].
    last: Option<Image>,
    frames: Vec<AnimationFrame>,
}

struct AnimationFrame {
    delay_ms: u32,
    /// Runs of changed pixels: `(first pixel, how many)`.
    runs: Vec<(u32, u32)>,
    /// The runs' pixels, one after the other.
    pixels: Vec<u8>,
}

impl Animation {
    /// Adds the next frame; every frame is the same size.
    pub fn push(&mut self, frame: GifFrame) {
        let image = frame.image;
        let mut runs: Vec<(u32, u32)> = Vec::new();
        let mut pixels = Vec::new();
        if let Some(last) = &self.last {
            assert_eq!((last.width, last.height), (image.width, image.height));
            let now = image.data.as_chunks::<4>().0;
            let before = last.data.as_chunks::<4>().0;
            for (i, _) in now
                .iter()
                .zip(before)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
            {
                let i = i as u32;
                match runs.last_mut() {
                    // A couple of unchanged pixels cost less than a run.
                    Some((start, len)) if i <= *start + *len + 2 => *len = i + 1 - *start,
                    _ => runs.push((i, 1)),
                }
            }
            runs.shrink_to_fit();
            pixels.reserve_exact(runs.iter().map(|r| r.1 as usize * 4).sum());
            for &(start, len) in &runs {
                let (start, len) = (start as usize * 4, len as usize * 4);
                pixels.extend_from_slice(&image.data[start..start + len]);
            }
        } else {
            self.first = Some(image.clone());
            self.current = Some(image.clone());
        }
        self.frames.push(AnimationFrame {
            delay_ms: frame.delay_ms,
            runs,
            pixels,
        });
        self.last = Some(image);
    }

    /// No more frames come.
    pub fn finish(&mut self) {
        self.last = None;
        self.frames.shrink_to_fit();
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// How many bytes the frames take.
    pub fn kept_bytes(&self) -> usize {
        let whole = [&self.first, &self.current, &self.last];
        let whole: usize = whole
            .iter()
            .map(|i| i.as_ref().map_or(0, |i| i.data.len()))
            .sum();
        let frames = self.frames.iter();
        whole
            + frames
                .map(|f| f.pixels.len() + f.runs.len() * 8)
                .sum::<usize>()
    }

    /// The frames' width in pixels.
    pub fn width(&self) -> u32 {
        self.first.as_ref().map_or(0, |i| i.width)
    }

    /// The frame showing `t_ms` after the start, looping.
    pub fn frame_at(&self, t_ms: f64) -> usize {
        let total: u32 = self.frames.iter().map(|f| f.delay_ms).sum();
        let mut t = t_ms.max(0.0) as u64 % total.max(1) as u64;
        for (i, f) in self.frames.iter().enumerate() {
            if t < f.delay_ms as u64 {
                return i;
            }
            t -= f.delay_ms as u64;
        }
        0
    }

    /// [`Animation::frame_at`] while frames are still being added: the
    /// newest is held rather than starting over.
    pub fn frame_so_far(&self, t_ms: f64) -> usize {
        let total: u32 = self.frames.iter().map(|f| f.delay_ms).sum();
        self.frame_at(t_ms.min(f64::from(total.max(1) - 1)))
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Frame `index`, whole.
    pub fn image(&mut self, index: usize) -> &Image {
        let first = self.first.as_ref().expect("an animation with frames");
        let current = self.current.as_mut().expect("an animation with frames");
        if index < self.shown {
            current.data.copy_from_slice(&first.data);
            self.shown = 0;
        }
        for frame in &self.frames[self.shown + 1..=index.max(self.shown)] {
            let mut from = 0;
            for &(start, len) in &frame.runs {
                let (start, len) = (start as usize * 4, len as usize * 4);
                current.data[start..start + len].copy_from_slice(&frame.pixels[from..from + len]);
                from += len;
            }
        }
        self.shown = index;
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_is_the_mean_of_the_pixels_under_each() {
        for (w, h) in [(1, 1), (1, 6), (7, 1), (8, 8), (9, 6), (6, 9), (33, 17)] {
            let mut image = Image::new(w, h);
            for (i, v) in image.data.iter_mut().enumerate() {
                *v = (i * 7919 % 251) as u8;
            }
            let half = image.half();
            assert_eq!((half.width, half.height), (w.div_ceil(2), h.div_ceil(2)));
            for y in 0..half.height {
                for x in 0..half.width {
                    let under: Vec<_> = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .into_iter()
                        .map(|(dx, dy)| (2 * x + dx, 2 * y + dy))
                        .filter(|&(sx, sy)| sx < w && sy < h)
                        .map(|(sx, sy)| image.pixel(sx, sy))
                        .collect();
                    let n = under.len() as u32;
                    let mean = std::array::from_fn(|c| {
                        ((under.iter().map(|p| u32::from(p[c])).sum::<u32>() + n / 2) / n) as u8
                    });
                    assert_eq!(half.pixel(x, y), mean, "{w}x{h} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn cover_fills_the_box_and_cuts_the_overflow_evenly() {
        // 40 x 20: left half red, right half blue, a green column in the
        // middle. Covering 10 x 10 scales it to 20 x 10 and keeps the
        // middle half.
        let mut image = Image::filled(40, 20, [255, 0, 0, 255]);
        for y in 0..20 {
            for x in 20..40 {
                let o = ((y * 40 + x) * 4) as usize;
                image.data[o..o + 4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let out = image.cover(10);
        assert_eq!((out.width, out.height), (10, 10));
        assert_eq!(out.pixel(0, 5), [255, 0, 0, 255]);
        assert_eq!(out.pixel(9, 5), [0, 0, 255, 255]);
        // Enlarging: 8 x 4 into 16 fills the height, keeps the middle.
        let small = Image::filled(8, 4, [0, 255, 0, 255]);
        let big = small.cover(16);
        assert_eq!((big.width, big.height), (16, 16));
        assert_eq!(big.pixel(8, 8), [0, 255, 0, 255]);
    }

    #[test]
    fn an_animation_gives_back_every_frame_in_any_order() {
        let path = crate::assets::resource_dir()
            .join("res/ui/interactive_tutorial.noinline/2_1_place_cutter.gif");
        let frames = Image::load_gif(&path).expect("gif");
        let small: Vec<Image> = frames.iter().map(|f| f.image.cover(120)).collect();
        let mut animation = Animation::default();
        for (image, frame) in small.iter().zip(&frames) {
            animation.push(GifFrame {
                image: image.clone(),
                delay_ms: frame.delay_ms,
            });
        }
        animation.finish();
        assert_eq!(animation.width(), 120);
        let n = small.len();
        // In order and round again, then jumps either way.
        for i in (0..n).chain(0..3).chain([n - 1, 5, 5, 20, 2, n - 2, 0]) {
            assert!(*animation.image(i) == small[i], "frame {i}");
        }
        let mut start = 0.0;
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(animation.frame_at(start), i);
            start += f.delay_ms as f64;
        }
        assert_eq!(animation.frame_at(start), 0, "it loops");
        let kept: usize = animation.frames.iter().map(|f| f.pixels.len()).sum();
        let whole = n * small[0].data.len();
        eprintln!("kept {kept} of {whole} bytes");
        assert!(kept * 4 < whole);
    }

    #[test]
    fn upstreams_tutorial_gif_decodes() {
        let path = crate::assets::resource_dir()
            .join("res/ui/interactive_tutorial.noinline/1_1_extractor.gif");
        let frames = Image::load_gif(&path).expect("gif");
        assert!(frames.len() > 10);
        assert!(frames.iter().all(|f| f.delay_ms >= 20));
        let first = &frames[0].image;
        assert!(first.width > 0 && first.data.chunks(4).any(|p| p[3] == 255));
    }

    #[test]
    fn bilinear_upscale_blends_between_pixel_centers() {
        let mut image = Image::new(2, 1);
        image.data = vec![0, 0, 0, 255, 200, 200, 200, 255];
        let big = image.upscaled_bilinear(4, 1);
        let reds: Vec<u8> = (0..4).map(|x| big.pixel(x, 0)[0]).collect();
        assert_eq!(reds, [0, 50, 150, 200]);
    }

    #[test]
    fn halving_averages() {
        let mut image = Image::new(2, 2);
        image.data = vec![
            255, 0, 0, 255, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(image.half().data, vec![64, 0, 0, 64]);
    }

    /// The shadow's blur as it's defined, a pixel at a time.
    #[test]
    fn a_box_shadow_is_blurred_as_defined() {
        for (w, h, radius, spread, blur, offset_y) in [
            (40.0, 22.0, 4.0, 0.0, 9.0, 3.0),
            (7.5, 60.25, 3.0, 2.0, 4.5, 0.0),
            (3.0, 3.0, 1.0, 0.0, 30.0, 1.0),
            (30.0, 90.0, 5.0, 0.0, 8.0, 2.0),
        ] {
            let (image, margin) = Image::box_shadow(w, h, radius, spread, blur, offset_y);
            let sigma: f32 = blur / 2.0;
            let (iw, ih) = (image.width as i32, image.height as i32);
            let k = (3.0 * sigma).ceil() as i32;
            let weight = |i: i32| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
            let sum: f32 = (-k..=k).map(weight).sum();
            let kernel: Vec<f32> = (-k..=k).map(|i| weight(i) / sum).collect();
            let at = |x: i32, y: i32| (y * iw + x) as usize;
            let mask: Vec<f32> = (0..iw * ih)
                .map(|i| {
                    rounded_rect_coverage(
                        (i % iw) as f32 + 0.5,
                        (i / iw) as f32 + 0.5,
                        margin - spread,
                        margin - spread,
                        w + 2.0 * spread,
                        h + 2.0 * spread,
                        radius + spread,
                    )
                })
                .collect();
            let pass = |src: &[f32], dx: i32, dy: i32| -> Vec<f32> {
                (0..iw * ih)
                    .map(|i| {
                        let mut acc = 0.0;
                        for (j, kv) in kernel.iter().enumerate() {
                            let o = j as i32 - k;
                            let (x, y) = (i % iw + o * dx, i / iw + o * dy);
                            if (0..iw).contains(&x) && (0..ih).contains(&y) {
                                acc += kv * src[at(x, y)];
                            }
                        }
                        acc
                    })
                    .collect()
            };
            let blurred = pass(&pass(&mask, 1, 0), 0, 1);
            for (i, b) in blurred.iter().enumerate() {
                let (x, y) = (i as i32 % iw, i as i32 / iw);
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside = rounded_rect_coverage(px, py, margin, margin - offset_y, w, h, radius);
                let a = (b * (1.0 - inside) * 255.0).round().clamp(0.0, 255.0) as u8;
                assert_eq!(image.pixel(x as u32, y as u32), [a; 4], "{x}, {y}");
            }
        }
    }

    /// Resizing as it's defined: each pixel the average of the source over
    /// its footprint.
    #[test]
    fn resizing_averages_each_footprint() {
        let mut image = Image::new(13, 9);
        for (i, v) in image.data.iter_mut().enumerate() {
            *v = (i * 57 + i / 11) as u8;
        }
        for (w, h) in [(7, 5), (10, 9), (100, 61), (13, 40)] {
            let out = image.resized(w, h);
            let (sx, sy) = (13.0 / w as f64, 9.0 / h as f64);
            let part = |at: u32, n: u32, scale: f64| {
                let from = n as f64 * scale;
                ((from + scale).min(at as f64 + 1.0) - from.max(at as f64)).max(0.0)
            };
            for (x, y) in (0..w * h).map(|i| (i % w, i / w)) {
                for c in 0..4 {
                    let (mut sum, mut total) = (0.0, 0.0);
                    for (fx, fy) in (0..13 * 9).map(|i| (i % 13, i / 13)) {
                        let weight = part(fx, x, sx) * part(fy, y, sy);
                        sum += image.pixel(fx, fy)[c] as f64 * weight;
                        total += weight;
                    }
                    let (want, got) = (sum / total, out.pixel(x, y)[c] as f64);
                    assert!(
                        (want - got).abs() <= 0.5 + 1e-6,
                        "{x}, {y}: {got} for {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn halving_an_even_image_gives_the_same_means() {
        let mut image = Image::new(6, 4);
        for (i, v) in image.data.iter_mut().enumerate() {
            *v = (i * 97 + i / 7) as u8;
        }
        let half = image.half();
        assert_eq!((half.width, half.height), (3, 2));
        for (x, y) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)] {
            for c in 0..4 {
                let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| u32::from(image.pixel(x * 2 + dx, y * 2 + dy)[c]))
                    .sum();
                assert_eq!(u32::from(half.pixel(x, y)[c]), (sum + 2) / 4);
            }
        }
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
