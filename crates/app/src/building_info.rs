//! The building placer's two panels (`hud/parts/building_placer.js`,
//! `css/ingame_hud/building_placer.scss`): the building info in the top
//! right (name, description, statistics, hotkey and tutorial picture; only
//! name, statistics and hotkey with `compactBuildingInfo`) and the variants
//! under it, which take clicks.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::format::format_big_number;
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::World;
use shapez_sim::building::{MetaBuilding, STORAGE_SIZE, Variant};
use shapez_sim::entity::UNDERGROUND_BELT_MAX_TILES_BY_TIER;
use shapez_sim::item_processor::ProcessorType;

use crate::hud::{DOM_BOLD, S, Ui, layout_rich_text, text_line, wrap};
use crate::input::{Key, bindings};

/// `color.adjust($colorGreenBright, $lightness: 10%)`.
const GREEN: Rgba = Rgba::from_rgba(137, 203, 140, 1.0);
/// `$ingameHudBg`.
const HUD_BG: Rgba = Rgba::from_rgba(51, 52, 59, 0.9);
/// `$colorBlueBright` at 0.8.
const ACTIVE: Rgba = Rgba::from_rgba(74, 151, 223, 0.8);

/// `round2Digits(n).toString()`.
fn round2(n: f64) -> String {
    let r = (n * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// `formatItemsPerSecond(speed, double)`.
pub fn format_items_per_second(speed: f64, double: bool) -> String {
    let base = if speed == 1.0 {
        t("ingame.buildingPlacement.infoTexts.oneItemPerSecond")
    } else {
        t("ingame.buildingPlacement.infoTexts.itemsPerSecond").replace(
            "<x>",
            &round2(speed).replace('.', &t("global.decimalSeparator")),
        )
    };
    if double {
        format!(
            "{base}  {}",
            t("ingame.buildingPlacement.infoTexts.itemsPerSecondDouble")
        )
    } else {
        base
    }
}

/// `getAdditionalStatistics(root, variant)`. In a puzzle
/// (`throughputDoesNotMatter`) no building shows a speed.
pub fn additional_statistics(
    world: &World,
    meta: MetaBuilding,
    variant: Variant,
) -> Vec<(String, String)> {
    // `upgradeImprovements`, kept with the world.
    let goals = &world.improvements;
    let no_speeds = world.mode.throughput_does_not_matter();
    let speed = |s: f64, double: bool| {
        if no_speeds {
            return Vec::new();
        }
        vec![(
            t("ingame.buildingPlacement.infoTexts.speed"),
            format_items_per_second(s, double),
        )]
    };
    let processor = |p: ProcessorType| goals.processor_base_speed(p);
    match meta {
        MetaBuilding::Belt => speed(goals.belt_base_speed(), false),
        MetaBuilding::Miner => speed(goals.miner_base_speed(), false),
        MetaBuilding::Balancer => {
            let multiplier = match variant {
                Variant::Merger
                | Variant::MergerInverse
                | Variant::Splitter
                | Variant::SplitterInverse => 1.0,
                _ => 2.0,
            };
            speed(processor(ProcessorType::Balancer) / 2.0 * multiplier, false)
        }
        MetaBuilding::Cutter => speed(
            processor(if variant == Variant::Quad {
                ProcessorType::CutterQuad
            } else {
                ProcessorType::Cutter
            }),
            false,
        ),
        MetaBuilding::Rotator => speed(
            processor(match variant {
                Variant::Ccw => ProcessorType::RotatorCcw,
                Variant::Rotate180 => ProcessorType::Rotator180,
                _ => ProcessorType::Rotator,
            }),
            false,
        ),
        MetaBuilding::Stacker => speed(processor(ProcessorType::Stacker), false),
        MetaBuilding::Mixer => speed(processor(ProcessorType::Mixer), false),
        MetaBuilding::Painter => match variant {
            Variant::Double => speed(processor(ProcessorType::PainterDouble), true),
            Variant::Quad => speed(processor(ProcessorType::PainterQuad), false),
            _ => speed(processor(ProcessorType::Painter), false),
        },
        MetaBuilding::UndergroundBelt => {
            let tier = usize::from(variant == Variant::Tier2);
            let mut stats = vec![(
                t("ingame.buildingPlacement.infoTexts.range"),
                t("ingame.buildingPlacement.infoTexts.tiles")
                    .replace("<x>", &UNDERGROUND_BELT_MAX_TILES_BY_TIER[tier].to_string()),
            )];
            stats.extend(speed(goals.underground_belt_base_speed(), false));
            stats
        }
        MetaBuilding::Storage => vec![(
            t("ingame.buildingPlacement.infoTexts.storage"),
            format_big_number(STORAGE_SIZE),
        )],
        MetaBuilding::Filter => speed(goals.belt_base_speed(), false),
        MetaBuilding::Trash
        | MetaBuilding::Hub
        | MetaBuilding::Wire
        | MetaBuilding::ConstantSignal
        | MetaBuilding::LogicGate
        | MetaBuilding::Lever
        | MetaBuilding::WireTunnel
        | MetaBuilding::Display
        | MetaBuilding::VirtualProcessor
        | MetaBuilding::Reader
        | MetaBuilding::Transistor
        | MetaBuilding::Analyzer
        | MetaBuilding::Comparator
        | MetaBuilding::ItemProducer
        | MetaBuilding::ConstantProducer
        | MetaBuilding::GoalAcceptor
        | MetaBuilding::Block => Vec::new(),
    }
}

/// `<id>` or `<id>-<variant>`.
fn sprite_name(meta: MetaBuilding, variant: Variant) -> String {
    if variant == Variant::Default {
        meta.id().to_string()
    } else {
        format!("{}-{}", meta.id(), variant.name())
    }
}

/// The `building_tutorials` picture, after `resources.scss` maps the
/// inverse balancers to theirs.
fn tutorial_picture(meta: MetaBuilding, variant: Variant) -> String {
    let variant = match variant {
        Variant::MergerInverse => Variant::Merger,
        Variant::SplitterInverse => Variant::Splitter,
        v => v,
    };
    format!("building_tutorials/{}.png", sprite_name(meta, variant))
}

/// `getPreviewSprite(0, variant)`: the atlas key.
fn preview_sprite(meta: MetaBuilding, variant: Variant) -> String {
    match meta {
        MetaBuilding::Belt => "buildings/belt_top".to_string(),
        MetaBuilding::UndergroundBelt => {
            if variant == Variant::Tier2 {
                "buildings/underground_belt_entry-tier2".to_string()
            } else {
                "buildings/underground_belt_entry".to_string()
            }
        }
        _ => format!("buildings/{}", sprite_name(meta, variant)),
    }
}

/// A `kbd`: 1.2rem tall, at least as wide, white with the key in
/// `$accentColorDark` (0.9rem on a 1.1rem line, 0.3rem to the sides).
fn kbd_width(canvas: &Canvas, ui: &Ui, key: Key) -> f32 {
    (canvas.measure(S, &key.label(), ui.r(0.9), false) + ui.r(0.6)).max(ui.r(1.2))
}

fn draw_kbd(canvas: &mut Canvas, ui: &Ui, key: Key, x: f32, top: f32, alpha: f32) -> f32 {
    let w = kbd_width(canvas, ui, key);
    canvas.rounded_rect(
        S,
        Rect::new(x, top, w, ui.r(1.2)),
        ui.r(0.3),
        Rgba::WHITE.with_alpha(alpha),
    );
    text_line(
        canvas,
        &key.label(),
        x + w / 2.0,
        top + ui.r(0.025),
        ui.r(1.1),
        ui.r(0.9),
        false,
        Rgba::hex(0x7d808a).with_alpha(alpha),
        Align::Center,
    );
    w
}

/// What the building info panel shows.
struct Info {
    label: Vec<String>,
    /// The description's lines (empty when compact).
    text: Vec<Vec<crate::hud::RichFragment>>,
    stats: Vec<(String, String)>,
    /// `Hotkey:` before its key.
    hotkey: Option<(String, Key)>,
}

/// The panel's box (outside the padding) and its contents' columns.
struct InfoLayout {
    rect: Rect,
    /// The label row's height (with its 0.2rem margin).
    label_h: f32,
    /// The second row's height.
    row_h: f32,
    stats_label_w: f32,
}

fn info(
    canvas: &Canvas,
    ui: &Ui,
    world: &World,
    meta: MetaBuilding,
    variant: Variant,
    compact: bool,
) -> Info {
    let key = format!("buildings.{}.{}", meta.id(), variant.name());
    let name = t(&format!("{key}.name")).to_uppercase();
    let label_w = if compact { f32::INFINITY } else { ui.r(24.0) };
    let label = wrap(canvas, &name, ui.r(1.3), false, label_w);
    let text = if compact {
        Vec::new()
    } else {
        layout_rich_text(
            canvas,
            &t(&format!("{key}.description")),
            ui.r(1.0),
            // Below 700px the picture is gone and its `auto` column empty.
            if shows_picture(ui) {
                ui.r(13.5)
            } else {
                ui.r(23.5)
            },
        )
    };
    let hotkey = bindings::building_key(meta.id()).map(|k| {
        let text = t("ingame.buildingPlacement.hotkeyLabel");
        let before = text
            .split("<key>")
            .next()
            .unwrap_or("")
            .trim_end()
            .to_string();
        (before, k)
    });
    Info {
        label,
        text,
        stats: additional_statistics(world, meta, variant),
        hotkey,
    }
}

/// `.buildingImage`: `display: none` on screens narrower than 700px.
fn shows_picture(ui: &Ui) -> bool {
    ui.w >= 700.0
}

fn layout(canvas: &Canvas, ui: &Ui, info: &Info, compact: bool) -> InfoLayout {
    let small = ui.r(1.0);
    let line = ui.r(1.3);
    let stats_label_w = info
        .stats
        .iter()
        .map(|(l, _)| canvas.measure(S, &format!("{l}:"), small, DOM_BOLD) + ui.r(0.5))
        .fold(0.0, f32::max);
    let label_h = info.label.len() as f32 * ui.r(1.7) + ui.r(0.2);
    let content_h =
        (info.text.len() + info.stats.len() + usize::from(info.hotkey.is_some())) as f32 * line;
    let inner_w = if compact {
        let label_w = info
            .label
            .iter()
            .map(|l| canvas.measure(S, l, ui.r(1.3), false))
            .fold(0.0, f32::max);
        let stats_w = info
            .stats
            .iter()
            .map(|(_, v)| stats_label_w + canvas.measure(S, v, small, false))
            .fold(0.0, f32::max);
        let hotkey_w = info.hotkey.as_ref().map_or(0.0, |(text, k)| {
            canvas.measure(S, text, small, DOM_BOLD) + ui.r(0.5) + kbd_width(canvas, ui, *k)
        });
        // The label still spans `grid-column: 1 / 3`, which adds an empty
        // second column and its 0.5rem gap.
        let gap = ui.r(0.5);
        (label_w - gap).max(stats_w).max(hotkey_w) + gap
    } else {
        ui.r(24.0)
    };
    // The picture spans both rows: the second grows to fill its 10rem.
    let row_h = if compact || !shows_picture(ui) {
        content_h
    } else {
        content_h.max(ui.r(10.0) - label_h)
    };
    let pad = ui.r(0.6);
    let w = inner_w + 2.0 * pad;
    let h = label_h + row_h + 2.0 * pad;
    InfoLayout {
        rect: Rect::new(ui.w - ui.r(1.0) - w, ui.r(6.0), w, h),
        label_h,
        row_h,
        stats_label_w,
    }
}

/// The variants panel's clickable boxes, in order.
pub type VariantRects = Vec<(Rect, Variant)>;

/// Draws both panels for the building being placed. Returns where the
/// variants are, for clicks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    canvas: &mut Canvas,
    ui: &Ui,
    world: &World,
    meta: MetaBuilding,
    variant: Variant,
    compact: bool,
    dark: bool,
    mouse: Option<[f32; 2]>,
    variant_fx: &dyn Fn(Variant, bool) -> crate::press::Amounts,
) -> VariantRects {
    draw_info(canvas, ui, world, meta, variant, compact, mouse);
    draw_variants(
        canvas, ui, world, meta, variant, compact, dark, mouse, variant_fx,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_info(
    canvas: &mut Canvas,
    ui: &Ui,
    world: &World,
    meta: MetaBuilding,
    variant: Variant,
    compact: bool,
    mouse: Option<[f32; 2]>,
) {
    let info = info(canvas, ui, world, meta, variant, compact);
    let l = layout(canvas, ui, &info, compact);
    let r = l.rect;
    // `.hovered`: faded to 10%, the picture hidden.
    let hovered =
        mouse.is_some_and(|m| m[0] > r.x && m[0] < r.x + r.w && m[1] > r.y && m[1] < r.y + r.h);
    let alpha = if hovered { 0.1 } else { 1.0 };
    canvas.rounded_rect(S, r, ui.r(0.6), HUD_BG.with_alpha(alpha));
    let pad = ui.r(0.6);
    let (x, y) = (r.x + pad, r.y + pad);
    let mut top = y;
    for line in &info.label {
        text_line(
            canvas,
            line,
            x,
            top,
            ui.r(1.7),
            ui.r(1.3),
            false,
            Rgba::WHITE.with_alpha(alpha),
            Align::Left,
        );
        top += ui.r(1.7);
    }
    let small = ui.r(1.0);
    let line_h = ui.r(1.3);
    let mut top = y + l.label_h;
    for line in &info.text {
        for frag in line {
            let color = if frag.bold {
                Rgba::WHITE
            } else {
                Rgba::hex(0xbbbbbb)
            };
            text_line(
                canvas,
                &frag.text,
                x + frag.x,
                top,
                line_h,
                small,
                DOM_BOLD && frag.bold,
                color.with_alpha(alpha),
                Align::Left,
            );
        }
        top += line_h;
    }
    // The statistics and the hotkey sit at the bottom of the second row.
    let rows = info.stats.len() + usize::from(info.hotkey.is_some());
    let mut top = y + l.label_h + l.row_h - rows as f32 * line_h;
    for (label, value) in &info.stats {
        text_line(
            canvas,
            &format!("{label}:"),
            x,
            top,
            line_h,
            small,
            DOM_BOLD,
            GREEN.with_alpha(alpha),
            Align::Left,
        );
        text_line(
            canvas,
            value,
            x + l.stats_label_w,
            top,
            line_h,
            small,
            false,
            Rgba::hex(0xbbbbbb).with_alpha(alpha),
            Align::Left,
        );
        top += line_h;
    }
    if let Some((text, key)) = &info.hotkey {
        text_line(
            canvas,
            text,
            x,
            top,
            line_h,
            small,
            DOM_BOLD,
            GREEN.with_alpha(alpha),
            Align::Left,
        );
        let kx = x + canvas.measure(S, text, small, DOM_BOLD) + ui.r(0.5);
        draw_kbd(
            canvas,
            ui,
            *key,
            kx,
            top + (line_h - ui.r(1.2)) / 2.0,
            alpha,
        );
    }
    if !compact && !hovered && shows_picture(ui) {
        let size = ui.r(10.0);
        let px = size.round().max(1.0) as u32;
        if let Some(region) =
            canvas
                .assets
                .ui_image_rounded(&tutorial_picture(meta, variant), px, px, ui.r(0.6))
        {
            canvas.sprite(
                S,
                &region,
                Rect::new(x + ui.r(24.0) - size, y, size, size),
                Rgba::WHITE,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn draw_variants(
    canvas: &mut Canvas,
    ui: &Ui,
    world: &World,
    meta: MetaBuilding,
    variant: Variant,
    compact: bool,
    dark: bool,
    mouse: Option<[f32; 2]>,
    variant_fx: &dyn Fn(Variant, bool) -> crate::press::Amounts,
) -> VariantRects {
    let available = meta.available_variants(&world.hub_goals);
    if available.len() <= 1 {
        return Vec::new();
    }
    let right = ui.w - ui.r(1.0);
    let mut top = if compact { ui.r(15.0) } else { ui.r(20.0) };
    // The explanation: "Press <key> to cycle variants.", uppercase,
    // right-aligned, with the key in a kbd.
    let text = t("ingame.buildingPlacement.cycleBuildingVariants").to_uppercase();
    let (before, after) = text.split_once("<KEY>").unwrap_or((&text, ""));
    let small = ui.r(1.0);
    let key = bindings::cycle_building_variants();
    let w_before = canvas.measure(S, before, small, DOM_BOLD);
    let w_after = canvas.measure(S, after, small, DOM_BOLD);
    let w_kbd = kbd_width(canvas, ui, key);
    let mut x = right - (w_before + w_kbd + w_after);
    let color = if dark {
        Rgba::WHITE.with_alpha(0.5)
    } else {
        Rgba::hex(0x555555)
    };
    let line_h = ui.r(1.3);
    text_line(
        canvas,
        before,
        x,
        top,
        line_h,
        small,
        DOM_BOLD,
        color,
        Align::Left,
    );
    x += w_before;
    draw_kbd(canvas, ui, key, x, top + (line_h - ui.r(1.2)) / 2.0, 1.0);
    x += w_kbd;
    text_line(
        canvas,
        after,
        x,
        top,
        line_h,
        small,
        DOM_BOLD,
        color,
        Align::Left,
    );
    // `.variants`: a grid whose items all sit in row 2, so an empty first
    // row and its 0.5rem gap come first.
    top += line_h + ui.r(0.5) + ui.r(0.5);
    let icon = ui.r(2.5);
    let pad = ui.r(0.3);
    let gap = ui.r(0.5);
    let dims: Vec<_> = available.iter().map(|&v| meta.dimensions(v)).collect();
    let row_h = dims.iter().map(|d| d.y as f32 * icon).fold(0.0, f32::max) + 2.0 * pad;
    let total_w: f32 = dims
        .iter()
        .map(|d| d.x as f32 * icon + 2.0 * pad)
        .sum::<f32>()
        + gap * (dims.len() - 1) as f32;
    let mut x = right - total_w;
    let mut rects = Vec::new();
    for (&v, d) in available.iter().zip(&dims) {
        let w = d.x as f32 * icon + 2.0 * pad;
        let rect = Rect::new(x, top, w, row_h);
        let active = v == variant;
        let hovered = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
        // `transition: background-color 0.12s ease-in-out`: the opacity
        // (0.5, 1 under the mouse or active) switches at once, the blue
        // fades in; the default `.pressed` scale(0.98) at once.
        let a = variant_fx(v, active || hovered);
        let opacity = if active || hovered { 1.0 } else { 0.5 };
        let bg = crate::press::mix(Rgba::from_rgba(51, 52, 59, 0.5), ACTIVE, a.hover);
        let start = canvas.list.len();
        canvas.rounded_rect(S, rect, ui.r(0.6), bg.with_alpha(opacity));
        let (iw, ih) = (d.x as f32 * icon, d.y as f32 * icon);
        if let Some(region) = canvas.assets.atlas.get(&preview_sprite(meta, v)) {
            canvas.sprite(
                S,
                &region,
                Rect::new(x + pad, top + (row_h - ih) / 2.0, iw, ih),
                Rgba::WHITE.with_alpha(opacity),
            );
        }
        crate::press::scale_drawn(canvas, start, rect, a.scale(0.98));
        rects.push((rect, v));
        x += w + gap;
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_read_as_upstreams() {
        let world = World::new_game(1, 60.0, Default::default());
        let speed = |m, v| additional_statistics(&world, m, v)[0].1.clone();
        // globalConfig: belts 2/s, processors 2/s times buildingSpeeds.
        assert_eq!(speed(MetaBuilding::Belt, Variant::Default), "2 items / s");
        assert_eq!(
            speed(MetaBuilding::Miner, Variant::Default),
            "0.4 items / s"
        );
        assert_eq!(
            speed(MetaBuilding::Balancer, Variant::Default),
            "4 items / s"
        );
        assert_eq!(
            speed(MetaBuilding::Balancer, Variant::Merger),
            "2 items / s"
        );
        assert_eq!(
            speed(MetaBuilding::Cutter, Variant::Default),
            "0.5 items / s"
        );
        assert_eq!(
            speed(MetaBuilding::Painter, Variant::Default),
            "0.33 items / s"
        );
        assert_eq!(
            speed(MetaBuilding::Painter, Variant::Double),
            "0.25 items / s  (x2)"
        );
        assert_eq!(format_items_per_second(1.0, false), "1 item / second");
        let tunnel = additional_statistics(&world, MetaBuilding::UndergroundBelt, Variant::Tier2);
        assert_eq!(tunnel[0], ("Range".into(), "9 tiles".into()));
        assert_eq!(
            additional_statistics(&world, MetaBuilding::Storage, Variant::Default)[0].1,
            "5k"
        );
        assert!(additional_statistics(&world, MetaBuilding::Trash, Variant::Default).is_empty());
    }

    #[test]
    fn narrow_screens_drop_the_picture_and_widen_the_text() {
        use shapez_render::assets::Assets;
        use shapez_render::camera::Camera;
        use shapez_render::draw::DrawList;
        let world = World::new_game(1, 60.0, Default::default());
        let mut assets = Assets::load_default().unwrap();
        let mut list = DrawList::default();
        let mut sizes = Vec::new();
        for w in [1280.0, 699.0] {
            let viewport = [w, 600.0];
            let canvas = Canvas::new(&mut list, &mut assets, Camera::new(viewport), 1.0);
            let ui = Ui::new(viewport);
            let i = info(
                &canvas,
                &ui,
                &world,
                MetaBuilding::Cutter,
                Variant::Default,
                false,
            );
            let l = layout(&canvas, &ui, &i, false);
            sizes.push((
                shows_picture(&ui),
                i.text.len(),
                (l.label_h + l.row_h) / ui.rem,
            ));
        }
        // Wide: the 10rem picture holds the panel open at least that tall;
        // narrow: the text takes the whole 23.5rem and the panel fits it.
        assert!(sizes[0].0 && !sizes[1].0);
        assert!(sizes[1].1 < sizes[0].1);
        assert!(sizes[0].2 >= 10.0, "{sizes:?}");
        assert!(sizes[1].2 < sizes[0].2);
    }

    #[test]
    fn pictures_and_sprites_follow_upstreams_names() {
        assert_eq!(
            tutorial_picture(MetaBuilding::Balancer, Variant::SplitterInverse),
            "building_tutorials/balancer-splitter.png"
        );
        assert_eq!(
            preview_sprite(MetaBuilding::UndergroundBelt, Variant::Tier2),
            "buildings/underground_belt_entry-tier2"
        );
        assert_eq!(
            preview_sprite(MetaBuilding::Rotator, Variant::Rotate180),
            "buildings/rotator-rotate180"
        );
    }
}
