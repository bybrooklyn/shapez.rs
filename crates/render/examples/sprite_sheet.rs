//! `sprite_sheet OUT_DIR [WIDTH]`: CE's static sprites as the atlas packs them, for
//! `tools/assets/sprites.sh`: `head.bin` and `sheet.png`.
use shapez_render::assets::{resource_dir, static_sprites};
use shapez_render::resources::Resources;
use shapez_render::sprite_pack::lay_out;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("an output folder"));
    let width = std::env::args()
        .nth(2)
        .map_or(384, |w| w.parse().expect("a width"));
    let sprites = static_sprites(&Resources::Dir(resource_dir())).expect("CE's files");
    let (head, sheet) = lay_out(&sprites, width);
    std::fs::write(dir.join("head.bin"), head).expect("head.bin");
    // The pixels as they are (premultiplied): `to_png` would divide the
    // alpha out and lose some.
    let file = std::fs::File::create(dir.join("sheet.png")).expect("sheet.png");
    let mut encoder = png::Encoder::new(file, sheet.width, sheet.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the header");
    writer.write_image_data(&sheet.data).expect("the pixels");
    println!(
        "{} sprites, {} x {}",
        sprites.len(),
        sheet.width,
        sheet.height
    );
}
