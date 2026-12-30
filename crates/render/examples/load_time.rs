//! Times what the game does before its first frame can be drawn: loading
//! the built-in pictures into the atlas (twice: the second run has the
//! program's pages in memory) and one language's strings.
use shapez_render::assets::Assets;
use std::time::Instant;

fn main() {
    for _ in 0..5 {
        let t = Instant::now();
        let mut assets = Assets::load_default().expect("the built-in pictures");
        let load = t.elapsed();
        let uploads = assets.atlas.take_uploads();
        let bytes: usize = uploads
            .iter()
            .flat_map(|u| &u.levels)
            .map(|l| l.data.len())
            .sum();
        let t = Instant::now();
        shapez_render::translations::set_language("de").expect("German");
        println!(
            "pictures {:.1} ms ({} sprites, {:.1} MB with mips, atlas {:.0}% full), strings {:.1} ms",
            load.as_secs_f64() * 1000.0,
            uploads.len(),
            bytes as f64 / 1e6,
            assets.atlas.fill() * 100.0,
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
}
