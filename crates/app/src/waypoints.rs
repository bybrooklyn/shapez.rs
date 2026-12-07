//! `HUDWaypoints` (`hud/parts/waypoints.js`), the parts outside the list
//! in the top right (which `hud.rs` draws): making, renaming and deleting
//! markers, and the markers drawn on the map overview.

use std::cmp::Ordering;

use shapez_render::camera::Camera;
use shapez_render::canvas::{Canvas, GAME_CANVAS_BOLD};
use shapez_render::draw::{Rect, Rgba};
use shapez_render::strings;
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::geometry::Vec2;
use shapez_sim::map::Layer;
use shapez_sim::save::Waypoint;
use shapez_sim::shape::Shape;

use crate::constant_signal::SHAPE_VIEWER_URL;
use crate::dialogs::{Dialogs, Form, Purpose, Validator};
use crate::hud::{S, Ui, effective_ui_scale, layout_rich_text, text_line};

/// `MAX_LABEL_LENGTH`.
pub const MAX_LABEL_LENGTH: usize = 71;

/// `getWaypointLabel`.
pub fn label(w: &Waypoint) -> String {
    w.label.clone().unwrap_or_else(strings::waypoints_hub)
}

/// `isWaypointDeletable`.
pub fn deletable(w: &Waypoint) -> bool {
    w.label.is_some()
}

/// `String.localeCompare` in ICU's root collation, as far as labels go:
/// spaces, then punctuation and symbols, then digits, then letters, case
/// and accents ignored at first; then accents; then lowercase before
/// uppercase.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    fn base(c: char) -> char {
        // The Latin-1 and Latin Extended-A letters with marks.
        const FROM: &str = "àáâãäåāăąçćĉċčďđèéêëēĕėęěĝğġģĥħìíîïĩīĭįıĵķĺļľŀłñńņňòóôõöøōŏőŕŗřśŝşšţťŧùúûüũūŭůűųŵýÿŷźżž";
        const TO: &str = "aaaaaaaaacccccddeeeeeeeeegggghhiiiiiiiiijklllllnnnnoooooooooorrrssssttttuuuuuuuuuuwyyyzzz";
        let lower = c.to_lowercase().next().unwrap_or(c);
        FROM.chars()
            .position(|f| f == lower)
            .and_then(|i| TO.chars().nth(i))
            .unwrap_or(lower)
    }
    fn primary(c: char) -> (u8, char) {
        if c.is_whitespace() {
            (0, c)
        } else if c.is_ascii_digit() {
            (2, c)
        } else if c.is_alphabetic() {
            (3, base(c))
        } else {
            (1, c)
        }
    }
    a.chars()
        .map(primary)
        .cmp(b.chars().map(primary))
        .then_with(|| {
            a.chars()
                .map(|c| c.to_lowercase().next().unwrap_or(c))
                .cmp(b.chars().map(|c| c.to_lowercase().next().unwrap_or(c)))
        })
        .then_with(|| {
            a.chars()
                .map(char::is_uppercase)
                .cmp(b.chars().map(char::is_uppercase))
        })
}

/// `sortWaypoints`: the hub first, then by label padded with zeros to 71.
pub fn sort(waypoints: &mut [Waypoint]) {
    let pad = |w: &Waypoint| {
        let l = label(w);
        let n = l.encode_utf16().count();
        l + &"0".repeat(MAX_LABEL_LENGTH.saturating_sub(n))
    };
    waypoints.sort_by(|a, b| match (&a.label, &b.label) {
        (None, _) => Ordering::Less,
        (_, None) => Ordering::Greater,
        _ => locale_compare(&pad(a), &pad(b)),
    });
}

/// `requestSaveMarker`: the dialog naming a new marker (`edit` none) or
/// renaming waypoint `edit`.
pub fn request_save_marker(
    dialogs: &mut Dialogs,
    waypoints: &[Waypoint],
    edit: Option<usize>,
    now: f64,
) {
    let current = edit.and_then(|i| waypoints.get(i));
    let default = current.and_then(|w| w.label.clone()).unwrap_or_default();
    let form = Form::new(
        Vec::new(),
        "",
        Some(SHAPE_VIEWER_URL),
        &default,
        Validator::MarkerName,
        now,
    );
    let desc = t("dialogs.createMarker.desc");
    match edit {
        Some(i) => dialogs.show_form(
            Purpose::EditMarker(i),
            &t("dialogs.createMarker.titleEdit"),
            &desc,
            form,
            &["delete:bad", "cancel", "ok:good"],
            true,
            now,
        ),
        None => dialogs.show_form(
            Purpose::CreateMarker,
            &t("dialogs.createMarker.title"),
            &desc,
            form,
            &["cancel", "ok:good"],
            true,
            now,
        ),
    }
}

/// `addWaypoint`: at `center` with the camera's zoom and the current
/// layer, then sorted.
pub fn add(
    waypoints: &mut Vec<Waypoint>,
    label: String,
    center: [f32; 2],
    zoom: f32,
    layer: Layer,
) {
    waypoints.push(Waypoint {
        label: Some(label),
        center: Vec2::new(center[0] as f64, center[1] as f64),
        zoom_level: zoom as f64,
        layer,
    });
    sort(waypoints);
}

/// `renameWaypoint`.
pub fn rename(waypoints: &mut [Waypoint], index: usize, label: String) {
    if let Some(w) = waypoints.get_mut(index) {
        w.label = Some(label);
    }
    sort(waypoints);
}

/// What `getWaypointScreenParams` finds for a marker on the overview.
struct ScreenParams {
    bounds: Rect,
    shape: Option<Shape>,
    text: String,
}

/// The markers drawn on the map overview (`drawOverlays`).
#[derive(Debug, Clone)]
pub struct Overlay {
    /// `currentMarkerOpacity`, eased each drawn frame.
    pub opacity: f32,
}

impl Default for Overlay {
    fn default() -> Overlay {
        Overlay { opacity: 1.0 }
    }
}

/// `getTextScale()`: 12px at a UI scale of 1.
fn text_size(camera: &Camera) -> f32 {
    effective_ui_scale(camera.viewport) * 12.0
}

/// `getWaypointScreenParams`: only on the overview.
fn screen_params(canvas: &Canvas, waypoint: &Waypoint, overview: bool) -> Option<ScreenParams> {
    if !overview {
        return None;
    }
    let camera = &canvas.camera;
    let scale = effective_ui_scale(camera.viewport);
    let (sx, sy) = camera.world_to_screen(waypoint.center.x as f32, waypoint.center.y as f32);
    let text = label(waypoint);
    let shape = Shape::is_valid_short_key(&text)
        .then(|| Shape::parse(&text).ok())
        .flatten();
    let text_w = if shape.is_some() {
        40.0
    } else {
        canvas.measure(S, &text, text_size(camera), true)
    };
    Some(ScreenParams {
        bounds: Rect::new(
            sx - 7.0 * scale,
            sy - 12.0 * scale,
            15.0 * scale + text_w,
            15.0 * scale,
        ),
        shape,
        text,
    })
}

/// `findCurrentIntersectedWaypoint`: the first marker under `pos`.
pub fn intersected(
    canvas: &Canvas,
    waypoints: &[Waypoint],
    pos: [f32; 2],
    overview: bool,
) -> Option<usize> {
    waypoints.iter().position(|w| {
        screen_params(canvas, w, overview).is_some_and(|p| p.bounds.contains(pos[0], pos[1]))
    })
}

impl Overlay {
    /// `drawOverlays`: each marker's box, its shape or label, and the
    /// layer's waypoint icon, faded in with the overview.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        waypoints: &[Waypoint],
        mouse: Option<[f32; 2]>,
        overview: bool,
    ) {
        let target = if overview { 1.0 } else { 0.0 };
        self.opacity += (target - self.opacity) * 0.08;
        if self.opacity < 0.01 {
            return;
        }
        let camera = canvas.camera;
        let scale = effective_ui_scale(camera.viewport);
        let size = text_size(&camera);
        let visible = Rect::new(0.0, 0.0, camera.viewport[0], camera.viewport[1]);
        for w in waypoints {
            let Some(p) = screen_params(canvas, w, overview) else {
                continue;
            };
            let b = p.bounds;
            // `visibleRect.containsRect`.
            if b.x < visible.x
                || b.y < visible.y
                || b.x + b.w > visible.x + visible.w
                || b.y + b.h > visible.y + visible.h
            {
                continue;
            }
            let pad_x = 7.0 * scale;
            let selected = mouse.is_some_and(|m| b.contains(m[0], m[1]));
            let alpha = self.opacity * if selected { 1.0 } else { 0.7 };
            canvas.rounded_rect(S, b, 6.0, Rgba::from_rgba(255, 255, 255, 0.7 * alpha));
            let mid = b.y + b.h / 2.0;
            if let Some(shape) = &p.shape {
                let item = 14.0 * scale;
                canvas.shape(
                    S,
                    shape,
                    b.x + pad_x + 6.0 * scale + item / 2.0,
                    mid,
                    item,
                    alpha,
                );
            } else {
                // `textBaseline = "middle"`: the em box centered on `mid`.
                let baseline = mid + canvas.assets.font.middle_baseline(size);
                canvas.text(
                    S,
                    &p.text,
                    b.x + pad_x + 6.0 * scale,
                    baseline,
                    size,
                    GAME_CANVAS_BOLD,
                    Rgba::hex(0x000000).with_alpha(alpha),
                    Align::Left,
                );
            }
            let sprite = match w.layer {
                Layer::Regular => "misc/waypoint",
                Layer::Wires => "misc/waypoint_wires",
            };
            canvas.named_centered(S, sprite, b.x + pad_x, mid, b.h * 0.6, alpha);
        }
    }
}

/// `#ingame_HUD_Waypoints_Hint`: on the map overview with hints on, a box
/// in the bottom right (`right/bottom: 1rem`, 15rem wide, `padding:
/// 0.7rem`) with the title at 1.3rem and the description at 1rem, the
/// marker key in a `<kbd>`.
pub(crate) fn draw_hint(canvas: &mut Canvas, ui: &Ui, key: &str) {
    let r = |v: f32| ui.r(v);
    let title = t("ingame.waypoints.waypoints");
    let desc =
        t("ingame.waypoints.description").replace("<keybinding>", &format!("<kbd>{key}</kbd>"));
    let lines = layout_rich_text(canvas, &desc, r(1.0), r(15.0));
    let h = r(0.7) + r(1.7) + lines.len() as f32 * r(1.3) + r(0.7);
    let w = r(15.0) + r(1.4);
    let rect = Rect::new(ui.w - r(1.0) - w, ui.h - r(1.0) - h, w, h);
    canvas.rounded_rect(S, rect, r(0.6), Rgba::from_rgba(0x33, 0x34, 0x3b, 0.9));
    let x0 = rect.x + r(0.7);
    text_line(
        canvas,
        &title,
        x0,
        rect.y + r(0.7),
        r(1.7),
        r(1.3),
        false,
        Rgba::hex(0xeeeeee),
        Align::Left,
    );
    let top0 = rect.y + r(0.7) + r(1.7);
    for (n, line) in lines.iter().enumerate() {
        let top = top0 + n as f32 * r(1.3);
        for frag in line {
            if frag.kbd {
                let kw = (canvas.measure(S, &frag.text.to_uppercase(), r(0.9), false) + r(0.6))
                    .max(r(1.2));
                let mid = top + r(1.3) / 2.0;
                let b = Rect::new(x0 + frag.x, mid - r(0.6), kw, r(1.2));
                canvas.rounded_rect(S, b, r(0.3), Rgba::WHITE);
                text_line(
                    canvas,
                    &frag.text.to_uppercase(),
                    b.x + b.w / 2.0,
                    b.y + r(0.05),
                    r(1.1),
                    r(0.9),
                    false,
                    Rgba::hex(0x7d808a),
                    Align::Center,
                );
            } else {
                let color = if frag.bold {
                    Rgba::WHITE
                } else {
                    Rgba::hex(0xbabcbf)
                };
                text_line(
                    canvas,
                    &frag.text,
                    x0 + frag.x,
                    top,
                    r(1.3),
                    r(1.0),
                    false,
                    color,
                    Align::Left,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(label: Option<&str>) -> Waypoint {
        Waypoint {
            label: label.map(str::to_string),
            center: Vec2::new(0.0, 0.0),
            zoom_level: 1.0,
            layer: Layer::Regular,
        }
    }

    #[test]
    fn sorting_keeps_the_hub_first_and_compares_as_icu() {
        let mut list = vec![
            wp(Some("b")),
            wp(Some("Base 2")),
            wp(None),
            wp(Some("base")),
            wp(Some("10")),
        ];
        sort(&mut list);
        let labels: Vec<_> = list.iter().map(|w| w.label.as_deref()).collect();
        // The zeros padding the labels count: digits come before letters
        // ("b000" before "base"), a space before digits ("base 2" before
        // "base0").
        assert_eq!(
            labels,
            [None, Some("10"), Some("b"), Some("Base 2"), Some("base")]
        );
    }

    #[test]
    fn locale_compare_matches_icu_on_simple_cases() {
        assert_eq!(locale_compare("a", "B"), Ordering::Less);
        assert_eq!(locale_compare("a", "A"), Ordering::Less);
        assert_eq!(locale_compare("é", "f"), Ordering::Less);
        assert_eq!(locale_compare("9", "a"), Ordering::Less);
        assert_eq!(locale_compare(" ", "-"), Ordering::Less);
        assert_eq!(locale_compare("-", "0"), Ordering::Less);
    }
}
