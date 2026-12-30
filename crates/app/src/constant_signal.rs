//! `HUDConstantSignalEdit` (`hud/parts/constant_signal_edit.js`): the
//! "set item" dialog of a constant signal, its item list and the signal
//! code parser behind its text box.

use shapez_render::translations::t;
use shapez_sim::World;
use shapez_sim::blueprint::BLUEPRINT_SHAPE_KEY;
use shapez_sim::color::Color;
use shapez_sim::entity::EntityId;
use shapez_sim::item::Item;
use shapez_sim::shape::Shape;

use crate::dialogs::{Dialogs, Form, Purpose, Validator};

/// `THIRDPARTY_URLS.shapeViewer`.
pub const SHAPE_VIEWER_URL: &str = "https://viewer.shapez.io";

/// `enumColors` in key order (`Object.values(COLOR_ITEM_SINGLETONS)`).
const COLORS: [Color; 8] = [
    Color::Red,
    Color::Green,
    Color::Blue,
    Color::Yellow,
    Color::Purple,
    Color::Cyan,
    Color::White,
    Color::Uncolored,
];

/// `parseSignalCode(entity, code)`: a color name, then (for an entity with
/// wired pins) `1`/`true` or `0`/`false`, then a shape's short key.
pub fn parse_signal_code(code: &str, wired: bool) -> Option<Item> {
    let code = code.trim();
    let lower = code.to_lowercase();
    if let Some(color) = Color::from_name(&lower) {
        return Some(Item::Color(color));
    }
    if wired {
        if code == "1" || lower == "true" {
            return Some(Item::Boolean(true));
        }
        if code == "0" || lower == "false" {
            return Some(Item::Boolean(false));
        }
    }
    Shape::parse(code).ok().map(Item::Shape)
}

/// The dialog's predefined items: with wired pins the two booleans, the
/// colors and the blueprint shape; without, four plain shapes and the
/// colors. Then the hub's goal and the pinned shapes.
pub fn items(world: &World, pinned: &[String], wired: bool) -> Vec<Item> {
    let shape = |key: &str| Shape::parse(key).ok().map(Item::Shape);
    let mut items: Vec<Item> = COLORS.iter().map(|&c| Item::Color(c)).collect();
    if wired {
        items.splice(0..0, [Item::Boolean(false), Item::Boolean(true)]);
        items.extend(shape(BLUEPRINT_SHAPE_KEY));
    } else {
        // `items.unshift(...shapes.reverse().map(...))`.
        let front = ["SuSuSuSu", "WuWuWuWu", "RuRuRuRu", "CuCuCuCu"];
        items.splice(0..0, front.iter().filter_map(|k| shape(k)));
    }
    items.push(Item::Shape(world.hub_goals.current_goal.definition));
    items.extend(pinned.iter().filter_map(|k| shape(k)));
    items
}

/// `editConstantSignal(entity, { deleteOnCancel })`.
pub fn open(
    dialogs: &mut Dialogs,
    world: &World,
    pinned: &[String],
    entity: EntityId,
    delete_on_cancel: bool,
    now: f64,
) {
    let Some(e) = world.entities.get(entity) else {
        return;
    };
    let Some(signal) = e.constant_signal() else {
        return;
    };
    let wired = e.wired_pins().is_some();
    let label = t("dialogs.editSignal.descShortKey");
    let form = Form::new(
        items(world, pinned, wired),
        &label,
        Some(SHAPE_VIEWER_URL),
        &signal.map(|s| s.as_copyable_key()).unwrap_or_default(),
        Validator::SignalCode { wired },
        now,
    );
    dialogs.show_form(
        Purpose::EditConstantSignal {
            entity,
            delete_on_cancel,
        },
        &t("dialogs.editConstantProducer.title"),
        &t("dialogs.editSignal.descItems"),
        form,
        &["cancel:bad:escape", "ok:good:enter"],
        // `closeButton: false`.
        false,
        now,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_codes_parse_like_upstream() {
        let shape = |k: &str| Some(Item::Shape(Shape::parse(k).unwrap()));
        assert_eq!(
            parse_signal_code("  Red ", true),
            Some(Item::Color(Color::Red))
        );
        assert_eq!(
            parse_signal_code("UNCOLORED", false),
            Some(Item::Color(Color::Uncolored))
        );
        assert_eq!(parse_signal_code("1", true), Some(Item::Boolean(true)));
        assert_eq!(parse_signal_code("True", true), Some(Item::Boolean(true)));
        assert_eq!(parse_signal_code("0", true), Some(Item::Boolean(false)));
        assert_eq!(parse_signal_code("false", true), Some(Item::Boolean(false)));
        // Booleans need wired pins.
        assert_eq!(parse_signal_code("1", false), None);
        assert_eq!(parse_signal_code(" CuCuCuCu ", true), shape("CuCuCuCu"));
        // Short keys are case sensitive.
        assert_eq!(parse_signal_code("cucucucu", true), None);
        assert_eq!(parse_signal_code("", true), None);
    }
}
