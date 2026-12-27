//! The interactive tutorial's steps (`tutorialsByLevel` in
//! `hud/parts/interactive_tutorial.js`): which hint applies to the world as
//! it stands. The HUD draws the hint; the conditions live here because they
//! read the simulation.

use crate::World;
use crate::entity::Component;
use crate::item_processor::ProcessorType;
use crate::worldgen::MapResource;

/// The id of the first hint of the current level whose condition holds
/// (`HUDInteractiveTutorial.update`), or `None` when the level has none.
///
/// Wires and levers aren't simulated yet, so level 21 reads as having none
/// placed, which is what upstream shows before the player builds any.
pub fn current_hint(world: &World) -> Option<&'static str> {
    // Through the per-component lists, not every entity: this runs each
    // frame, and a big factory has hundreds of thousands of belts.
    let processors = |ty: ProcessorType| {
        world
            .entities
            .with(Component::ItemProcessor)
            .iter()
            .filter_map(|&id| world.entities.get(id))
            .filter(|e| {
                e.item_processor
                    .as_ref()
                    .is_some_and(|p| p.processor_type == ty)
            })
            .count()
    };
    let miners = || {
        world
            .entities
            .with(Component::Miner)
            .iter()
            .filter_map(|&id| world.entities.get(id))
            .filter(|e| e.miner.is_some())
    };
    let level = world.hub_goals.level;
    let hints: &[(&'static str, &dyn Fn() -> bool)] = match level {
        1 => &[
            ("1_1_extractor", &|| miners().count() == 0),
            ("1_2_conveyor", &|| !miner_feeds_hub(world)),
            ("1_3_expand", &|| true),
        ],
        2 => &[
            ("2_1_place_cutter", &|| {
                processors(ProcessorType::Cutter) == 0
            }),
            ("2_2_place_trash", &|| processors(ProcessorType::Trash) == 0),
            ("2_3_more_cutters", &|| true),
        ],
        3 => &[("3_1_rectangles", &|| {
            // Four miners on rectangle patches and ten delivered.
            let on_rectangles = miners()
                .filter(|e| {
                    let o = e.static_map.origin;
                    let below = world
                        .map
                        .chunk_at_tile(o.x, o.y)
                        .and_then(|c| c.lower_layer_at(o.x, o.y));
                    matches!(below, Some(MapResource::Shape(s)) if s.to_short_key() == "RuRuRuRu")
                })
                .count();
            world.hub_goals.current_goal_delivered(&world.analytics) < 10.0 || on_rectangles < 4
        })],
        21 => &[
            ("21_1_place_quad_painter", &|| {
                processors(ProcessorType::PainterQuad) == 0
            }),
            // No wires exist yet: fewer than five.
            ("21_2_switch_to_wires", &|| true),
        ],
        _ => &[],
    };
    hints.iter().find(|(_, cond)| cond()).map(|(id, _)| *id)
}

/// Hint 1.2's test: some belt path ends in the hub and is the path a
/// miner's first ejector slot feeds.
fn miner_feeds_hub(world: &World) -> bool {
    world.belts.path_ids().iter().any(|&id| {
        let path = world.belts.get(id);
        let to_hub = path
            .bound_acceptor
            .target()
            .and_then(|t| world.entities.get(t))
            .is_some_and(|e| e.hub);
        to_hub
            && world.entities.iter().any(|e| {
                e.miner.is_some()
                    && e.item_ejector
                        .as_ref()
                        .and_then(|ej| ej.slots.first())
                        .is_some_and(|s| s.cached_belt_path == Some(id))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::{MetaBuilding, Variant};
    use crate::{Direction, TileVec};

    #[test]
    fn level_one_walks_through_its_three_hints() {
        let mut world = World::new_game(1234, 60.0, Default::default());
        assert_eq!(current_hint(&world), Some("1_1_extractor"));
        // A miner left of the hub, facing right, then belts into the hub.
        let shape = (-30..-2)
            .find(|&x| {
                matches!(
                    world.map.lower_layer_content_xy(x, 0),
                    Some(MapResource::Shape(_))
                )
            })
            .map(|x| (x, 0));
        let (mx, my) = shape.unwrap_or((-6, 0));
        world
            .place_building_like_player(
                MetaBuilding::Miner,
                TileVec::new(mx, my),
                Direction::Right.to_angle(),
                Variant::Default,
            )
            .expect("miner");
        assert_eq!(current_hint(&world), Some("1_2_conveyor"));
        for x in mx + 1..-2 {
            world
                .place_building_like_player(
                    MetaBuilding::Belt,
                    TileVec::new(x, my),
                    Direction::Right.to_angle(),
                    Variant::Default,
                )
                .expect("belt");
        }
        for _ in 0..3 {
            world.tick();
        }
        assert_eq!(current_hint(&world), Some("1_3_expand"));
    }
}
