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

/// `T.storyRewards[reward].desc` as plain text: markup dropped, `<br>`
/// breaks as blank lines.
pub fn reward_description(reward: Reward) -> &'static str {
    match reward {
        Reward::CutterAndTrash => {
            "You just unlocked the cutter, which cuts shapes in half from top to bottom regardless of its orientation!\n\nBe sure to get rid of the waste, or otherwise it will clog and stall - For this purpose I have given you the trash, which destroys everything you put into it!"
        }
        Reward::Rotator => {
            "The rotator has been unlocked! It rotates shapes clockwise by 90 degrees."
        }
        Reward::Painter => {
            "The painter has been unlocked - Extract some color veins (just as you do with shapes) and combine it with a shape in the painter to color them!\n\nPS: If you are colorblind, there is a colorblind mode in the settings!"
        }
        Reward::Mixer => {
            "The mixer has been unlocked - It mixes two colors using additive blending!"
        }
        Reward::Stacker => {
            "You can now combine shapes with the stacker! Both inputs are combined, and if they can be put next to each other, they will be fused. If not, the right input is stacked on top of the left input!"
        }
        Reward::Balancer => {
            "The multifunctional balancer has been unlocked - It can be used to build bigger factories by splitting and merging items onto multiple belts!"
        }
        Reward::Tunnel => {
            "The tunnel has been unlocked - You can now tunnel items below belts and buildings with it!"
        }
        Reward::RotatorCcw => {
            "You have unlocked a variant of the rotator - It allows you to rotate shapes counter-clockwise! To build it, select the rotator and press 'T' to cycle through its variants!"
        }
        Reward::Rotator180 => {
            "You just unlocked the 180 degrees rotator! - It allows you to rotate a shape by 180 degrees (Surprise! :D)"
        }
        Reward::MinerChainable => {
            "You have unlocked the chained extractor! It can forward its resources to other extractors so you can more efficiently extract resources!\n\nPS: The old extractor has been replaced in your toolbar now!"
        }
        Reward::UndergroundBeltTier2 => {
            "You have unlocked a new variant of the tunnel - It has a bigger range, and you can also mix-n-match those tunnels now!"
        }
        Reward::BeltReader => {
            "You have now unlocked the belt reader! It allows you to measure the throughput of a belt.\n\nAnd wait until you unlock wires - then it gets really useful!"
        }
        Reward::Splitter => {
            "You have unlocked a splitter variant of the balancer - It accepts one input and splits them into two!"
        }
        Reward::CutterQuad => {
            "You have unlocked a variant of the cutter - It allows you to cut shapes in four parts instead of just two!"
        }
        Reward::PainterDouble => {
            "You have unlocked a variant of the painter - It works similar to the regular painter but processes two shapes at once, consuming just one color instead of two!"
        }
        Reward::Storage => {
            "You have unlocked the storage building - It allows you to store items up to a given capacity!\n\nIt prioritizes the left output, so you can also use it as an overflow gate!"
        }
        Reward::Merger => {
            "You have unlocked a merger variant of the balancer - It accepts two inputs and merges them into one belt!"
        }
        Reward::WiresPainterAndLevers => {
            "You just unlocked the Wires Layer: It is a separate layer on top of the regular layer and introduces a lot of new mechanics!\n\nFor the beginning I unlocked you the Quad Painter - Connect the slots you would like to paint with on the wires layer!\n\nTo switch to the wires layer, press E.\n\nPS: Enable hints in the settings to activate the wires tutorial!"
        }
        Reward::Display => {
            "You have unlocked the Display - Connect a signal on the wires layer to visualize it!\n\nPS: Did you notice the belt reader and storage output their last read item? Try showing it on a display!"
        }
        Reward::ConstantSignal => {
            "You unlocked the constant signal building on the wires layer! This is useful to connect it to item filters for example.\n\nThe constant signal can emit a shape, color or boolean (1 or 0)."
        }
        Reward::LogicGates => {
            "You unlocked logic gates! You don't have to be excited about this, but it's actually super cool!\n\nWith logic gates you can now compute AND, OR, XOR and NOT operations.\n\nAs a bonus on top I also just gave you a transistor!"
        }
        Reward::VirtualProcessing => {
            "I just gave a whole bunch of new buildings which allow you to simulate the processing of shapes!\n\nYou can now simulate a cutter, rotator, stacker and more on the wires layer! With this you now have three options to continue the game:\n\n- Build an automated machine to create any possible shape requested by the HUB (I recommend to try it!).\n\n- Build something cool with wires.\n\n- Continue to play normally.\n\nWhatever you choose, remember to have fun!"
        }
        Reward::Filter => {
            "You unlocked the Item Filter! It will route items either to the top or the right output depending on whether they match the signal from the wires layer or not.\n\nYou can also pass in a boolean signal (1 or 0) to entirely activate or disable it."
        }
        Reward::DemoEnd => "You have reached the end of the demo version!",
        Reward::Blueprints => {
            "You can now copy and paste parts of your factory! Select an area (Hold CTRL, then drag with your mouse), and press 'C' to copy it.\n\nPasting it is not free, you need to produce blueprint shapes to afford it! (Those you just delivered)."
        }
        Reward::Freeplay => {
            "You did it! You unlocked the free-play mode! This means that shapes are now randomly generated!\n\nSince the hub will require a throughput from now on, I highly recommend to build a machine which automatically delivers the requested shape!\n\nThe HUB outputs the requested shape on the wires layer, so all you have to do is to analyze it and automatically configure your factory based on that."
        }
        Reward::NoReward => {
            "This level gave you no reward, but the next one will!\n\nPS: Better not destroy your existing factory - You'll need all those shapes later to unlock upgrades!"
        }
        Reward::NoRewardFreeplay => "Congratulations!",
    }
}

/// `T.shopUpgrades[id].name`.
pub fn upgrade_name(id: shapez_sim::levels::UpgradeId) -> &'static str {
    use shapez_sim::levels::UpgradeId;
    match id {
        UpgradeId::Belt => "Belts, Distributor & Tunnels",
        UpgradeId::Miner => "Extraction",
        UpgradeId::Processors => "Cutting, Rotating & Stacking",
        UpgradeId::Painting => "Mixing & Painting",
    }
}

/// `T.shopUpgrades[id].description`.
pub const UPGRADE_DESCRIPTION: &str = "Speed x<currentMult> → x<newMult>";
/// `T.ingame.shop.*`.
pub const SHOP_TITLE: &str = "Upgrades";
pub const SHOP_BUTTON_UNLOCK: &str = "Upgrade";
pub const SHOP_TIER: &str = "Tier <x>";
pub const SHOP_MAXIMUM_LEVEL: &str = "MAXIMUM LEVEL (Speed x<currentMult>)";
/// `T.ingame.levelCompleteNotification.*`.
pub const LEVEL_TITLE: &str = "Level <level>";
pub const LEVEL_COMPLETED: &str = "Completed";
pub const LEVEL_UNLOCK_TEXT: &str = "Unlocked <reward>!";
pub const LEVEL_BUTTON_NEXT: &str = "Next Level";
/// `T.ingame.notifications.*`.
pub const NOTIFICATION_NEW_UPGRADE: &str = "A new upgrade is available!";
pub const NOTIFICATION_GAME_SAVED: &str = "Your game has been saved.";
pub const NOTIFICATION_FREEPLAY_LEVEL_COMPLETE: &str = "Level <level> has been completed!";

/// `T.ingame.keybindingsOverlay`.
pub mod keybindings_overlay {
    pub const MOVE_MAP: &str = "Move";
    pub const SELECT_BUILDINGS: &str = "Select area";
    pub const STOP_PLACEMENT: &str = "Stop placement";
    pub const ROTATE_BUILDING: &str = "Rotate building";
    pub const PLACE_MULTIPLE: &str = "Place multiple";
    pub const PLACE_BUILDING: &str = "Place building";
    pub const CREATE_MARKER: &str = "Create marker";
    pub const DELETE: &str = "Delete";
    pub const LOCK_BELT_DIRECTION: &str = "Enable belt planner";
    pub const PLANNER_SWITCH_SIDE: &str = "Flip planner side";
    pub const PIPETTE: &str = "Pipette";
    pub const SWITCH_LAYERS: &str = "Switch layers";
}
