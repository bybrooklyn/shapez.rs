//! Sample lines of text drawn with shapez.rs's glyphs, as `Canvas::text`
//! puts them on screen (baseline on a pixel row, pen to a quarter pixel),
//! composited on the CPU, beside the same lines from upstream's Chromium
//! (`tools/parity/text_probe.mjs`).
//!
//!   cargo run -p shapez-app --example text_probe DIR
//!   UPSTREAM=... node tools/parity/text_probe.mjs CONFIG_DIR DIR
//!
//! Writes DIR/samples.json (what the script draws) and DIR/ours.png; with
//! DIR/upstream.png there too, prints each row's ink in both.
use shapez_render::image::Image;
use shapez_render::text::{Font, apply_coverage_table, coverage_table, luminance_bucket};

struct Sample {
    text: &'static str,
    size: f32,
    bold: bool,
    color: [u8; 3],
    bg: [u8; 3],
    x: f32,
    /// `globalAlpha`.
    alpha: f32,
}

const SAMPLES: &[Sample] = &[
    Sample {
        text: "HUB Hub marker 0123",
        size: 16.416,
        bold: true,
        color: [0, 0, 0],
        bg: [255, 255, 255],
        x: 10.0,
        alpha: 1.0,
    },
    Sample {
        text: "HUB Hub marker 0123",
        size: 16.416,
        bold: false,
        color: [0, 0, 0],
        bg: [255, 255, 255],
        x: 10.0,
        alpha: 1.0,
    },
    Sample {
        text: "HUB Hub marker 0123",
        size: 16.416,
        bold: true,
        color: [0, 0, 0],
        bg: [255, 255, 255],
        x: 10.5,
        alpha: 1.0,
    },
    Sample {
        text: "Level 1 Deliver shapes",
        size: 13.0,
        bold: false,
        color: [0, 0, 0],
        bg: [255, 255, 255],
        x: 10.0,
        alpha: 1.0,
    },
    Sample {
        text: "Level 1 Deliver shapes",
        size: 13.0,
        bold: true,
        color: [255, 255, 255],
        bg: [0x33, 0x33, 0x33],
        x: 10.0,
        alpha: 1.0,
    },
    Sample {
        text: "Settings Play Continue",
        size: 20.0,
        bold: false,
        color: [0x55, 0x55, 0x55],
        bg: [0xee, 0xee, 0xee],
        x: 10.25,
        alpha: 1.0,
    },
    Sample {
        text: "HUB Hub marker 0123",
        size: 16.416,
        bold: true,
        color: [0, 0, 0],
        bg: [0xf3, 0xa6, 0xa8],
        x: 10.0,
        alpha: 0.7,
    },
    Sample {
        text: "HUB Hub marker 0123",
        size: 16.416,
        bold: true,
        color: [0, 0, 0],
        bg: [0xe2, 0xe4, 0xe9],
        x: 10.0,
        alpha: 0.7,
    },
    Sample {
        text: "small text 11px",
        size: 11.0,
        bold: false,
        color: [0, 0, 0],
        bg: [255, 255, 255],
        x: 10.0,
        alpha: 1.0,
    },
];

const ROW: u32 = 40;
const WIDTH: u32 = 480;

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: text_probe DIR"));
    std::fs::create_dir_all(&dir).expect("dir");
    let json: Vec<String> = SAMPLES
        .iter()
        .map(|s| {
            format!(
                r#"{{"text": {:?}, "size": {}, "bold": {}, "color": "{}", "bg": "{}", "x": {}, "alpha": {}}}"#,
                s.text,
                s.size,
                s.bold,
                hex(s.color),
                hex(s.bg),
                s.x,
                s.alpha
            )
        })
        .collect();
    std::fs::write(
        dir.join("samples.json"),
        format!("[\n{}\n]\n", json.join(",\n")),
    )
    .expect("json");

    let font = Font::new();
    let mut image = Image::new(WIDTH, ROW * SAMPLES.len() as u32);
    for (i, s) in SAMPLES.iter().enumerate() {
        let top = i as u32 * ROW;
        for y in top..top + ROW {
            for x in 0..WIDTH {
                let o = ((y * WIDTH + x) * 4) as usize;
                image.data[o..o + 4].copy_from_slice(&[s.bg[0], s.bg[1], s.bg[2], 255]);
            }
        }
        let rgb = s.color.map(|c| c as f32 / 255.0);
        let table = coverage_table(luminance_bucket(rgb));
        let px = (s.size * 64.0).round() / 64.0;
        let baseline = (top + 28) as i32;
        let mut pen = s.x;
        let mut prev = None;
        for c in s.text.chars() {
            if let Some(p) = prev {
                pen += font.kern(p, c, px);
            }
            let mut fx = pen.floor();
            let mut phase = ((pen - fx) * 4.0).round() as u32;
            if phase == 4 {
                fx += 1.0;
                phase = 0;
            }
            let mut g = font.rasterize_glyph(c, px, s.bold, phase);
            apply_coverage_table(&mut g.image, &table);
            let x0 = fx as i32 + g.left as i32;
            let y0 = baseline - g.top as i32;
            for gy in 0..g.image.height {
                for gx in 0..g.image.width {
                    let a = g.image.data[((gy * g.image.width + gx) * 4 + 3) as usize] as f32
                        / 255.0
                        * s.alpha;
                    let (x, y) = (x0 + gx as i32, y0 + gy as i32);
                    if a == 0.0 || x < 0 || y < 0 || x >= WIDTH as i32 || y >= image.height as i32 {
                        continue;
                    }
                    let o = ((y as u32 * WIDTH + x as u32) * 4) as usize;
                    for ch in 0..3 {
                        let d = image.data[o + ch] as f32;
                        image.data[o + ch] = (d + (s.color[ch] as f32 - d) * a).round() as u8;
                    }
                }
            }
            pen += font.advance(c, px, s.bold);
            prev = Some(c);
        }
    }
    std::fs::write(dir.join("ours.png"), image.to_png()).expect("png");

    let Ok(up) = Image::decode_png_bytes(
        &std::fs::read(dir.join("upstream.png")).unwrap_or_default(),
        "upstream.png",
    ) else {
        return;
    };
    // Per row: the ink (how far each pixel is from the background, summed),
    // and the mean difference between the two.
    for (i, s) in SAMPLES.iter().enumerate() {
        let (mut ink_up, mut ink_ours, mut diff) = (0.0f64, 0.0f64, 0.0f64);
        for y in i as u32 * ROW..(i as u32 + 1) * ROW {
            for x in 0..WIDTH {
                let o = ((y * WIDTH + x) * 4) as usize;
                for ch in 0..3 {
                    let b = s.bg[ch] as f64;
                    let u = up.data[o + ch] as f64;
                    let w = image.data[o + ch] as f64;
                    ink_up += (u - b).abs();
                    ink_ours += (w - b).abs();
                    diff += (u - w).abs();
                }
            }
        }
        println!(
            "{:<26} {:>6}px {:<5} ink up {:>8.0} ours {:>8.0} ({:+.1}%)  diff {:.0}",
            s.text,
            s.size,
            if s.bold { "bold" } else { "" },
            ink_up,
            ink_ours,
            (ink_ours / ink_up - 1.0) * 100.0,
            diff
        );
    }
}
