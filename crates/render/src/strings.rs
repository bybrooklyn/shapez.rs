//! The English strings the renderer draws, from upstream's
//! `translations/base-en.yaml`.

use shapez_sim::Reward;

/// `T.storyRewards[reward].title`.
pub fn reward_title(reward: Reward) -> &'static str {
    match reward {
        Reward::CutterAndTrash => "Cutting Shapes",
        Reward::Rotator => "Rotating",
        Reward::Painter => "Painting",
        Reward::Mixer => "Color Mixing",
        Reward::Stacker => "Stacker",
        Reward::Balancer => "Balancer",
        Reward::Tunnel => "Tunnel",
        Reward::RotatorCcw => "CCW Rotating",
        Reward::MinerChainable => "Chaining Extractor",
        Reward::UndergroundBeltTier2 => "Tunnel Tier II",
        Reward::Merger => "Compact Merger",
        Reward::Splitter => "Compact Splitter",
        Reward::BeltReader => "Belt reader",
        Reward::CutterQuad => "Quad Cutter",
        Reward::PainterDouble => "Double Painting",
        Reward::Storage => "Storage",
        Reward::Blueprints => "Blueprints",
        Reward::Rotator180 => "Rotator (180°)",
        Reward::WiresPainterAndLevers => "Wires & Quad Painter",
        Reward::Filter => "Item Filter",
        Reward::Display => "Display",
        Reward::ConstantSignal => "Constant Signal",
        Reward::LogicGates => "Logic Gates",
        Reward::VirtualProcessing => "Virtual Processing",
        Reward::NoReward => "Next level",
        Reward::NoRewardFreeplay => "Next level",
        Reward::Freeplay => "Freeplay",
        Reward::DemoEnd => "End of Demo",
    }
}

/// `T.buildings.hub.*`.
pub const HUB_DELIVER: &str = "Deliver";
pub const HUB_TO_UNLOCK: &str = "to unlock";
pub const HUB_LEVEL_SHORTCUT: &str = "LVL";
pub const HUB_END_OF_DEMO: &str = "End of Demo";

/// `T.ingame.statistics.shapesDisplayUnits.second`.
pub const SHAPES_PER_SECOND: &str = "<shapes> / s";
