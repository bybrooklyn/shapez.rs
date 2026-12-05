//! The regular game mode's story levels and upgrade tiers: upstream
//! `modes/levels.js` (`REGULAR_MODE_LEVELS`), `tutorial_goals.js`
//! (`enumHubGoalRewards`) and `modes/regular.js` (`generateUpgrades`), plus
//! `findNiceValue` / `findNiceIntegerValue` from `core/utils.js`, which the
//! upgrade table generation rounds every cost with.

use std::sync::OnceLock;

use crate::rng::js_round;

/// `enumHubGoalRewards`, in upstream's declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reward {
    CutterAndTrash,
    Rotator,
    Painter,
    Mixer,
    Stacker,
    Balancer,
    Tunnel,
    RotatorCcw,
    Rotator180,
    MinerChainable,
    UndergroundBeltTier2,
    BeltReader,
    Splitter,
    CutterQuad,
    PainterDouble,
    Storage,
    Merger,
    WiresPainterAndLevers,
    Display,
    ConstantSignal,
    LogicGates,
    VirtualProcessing,
    Filter,
    DemoEnd,
    Blueprints,
    Freeplay,
    NoReward,
    NoRewardFreeplay,
}

impl Reward {
    pub const ALL: [Reward; 28] = [
        Reward::CutterAndTrash,
        Reward::Rotator,
        Reward::Painter,
        Reward::Mixer,
        Reward::Stacker,
        Reward::Balancer,
        Reward::Tunnel,
        Reward::RotatorCcw,
        Reward::Rotator180,
        Reward::MinerChainable,
        Reward::UndergroundBeltTier2,
        Reward::BeltReader,
        Reward::Splitter,
        Reward::CutterQuad,
        Reward::PainterDouble,
        Reward::Storage,
        Reward::Merger,
        Reward::WiresPainterAndLevers,
        Reward::Display,
        Reward::ConstantSignal,
        Reward::LogicGates,
        Reward::VirtualProcessing,
        Reward::Filter,
        Reward::DemoEnd,
        Reward::Blueprints,
        Reward::Freeplay,
        Reward::NoReward,
        Reward::NoRewardFreeplay,
    ];

    /// The upstream key (and value), e.g. `"reward_cutter_and_trash"`.
    pub fn name(self) -> &'static str {
        match self {
            Reward::CutterAndTrash => "reward_cutter_and_trash",
            Reward::Rotator => "reward_rotator",
            Reward::Painter => "reward_painter",
            Reward::Mixer => "reward_mixer",
            Reward::Stacker => "reward_stacker",
            Reward::Balancer => "reward_balancer",
            Reward::Tunnel => "reward_tunnel",
            Reward::RotatorCcw => "reward_rotator_ccw",
            Reward::Rotator180 => "reward_rotator_180",
            Reward::MinerChainable => "reward_miner_chainable",
            Reward::UndergroundBeltTier2 => "reward_underground_belt_tier_2",
            Reward::BeltReader => "reward_belt_reader",
            Reward::Splitter => "reward_splitter",
            Reward::CutterQuad => "reward_cutter_quad",
            Reward::PainterDouble => "reward_painter_double",
            Reward::Storage => "reward_storage",
            Reward::Merger => "reward_merger",
            Reward::WiresPainterAndLevers => "reward_wires_painter_and_levers",
            Reward::Display => "reward_display",
            Reward::ConstantSignal => "reward_constant_signal",
            Reward::LogicGates => "reward_logic_gates",
            Reward::VirtualProcessing => "reward_virtual_processing",
            Reward::Filter => "reward_filter",
            Reward::DemoEnd => "reward_demo_end",
            Reward::Blueprints => "reward_blueprints",
            Reward::Freeplay => "reward_freeplay",
            Reward::NoReward => "no_reward",
            Reward::NoRewardFreeplay => "no_reward_freeplay",
        }
    }

    pub fn from_name(name: &str) -> Option<Reward> {
        Reward::ALL.into_iter().find(|r| r.name() == name)
    }
}

/// `LevelDefinition`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelDefinition {
    /// Short key of the shape to deliver.
    pub shape: &'static str,
    pub required: f64,
    pub reward: Reward,
    /// The goal is a delivery *rate* (shapes per second), not a total.
    pub throughput_only: bool,
}

/// `finalGameShape` (the "logo" shape).
pub const FINAL_GAME_SHAPE: &str = "RuCw--Cw:----Ru--";
/// `rocketShape`.
pub const ROCKET_SHAPE: &str = "CbCuCbCu:Sr------:--CrSrCr:CwCwCwCw";
/// `preparementShape`.
pub const PREPAREMENT_SHAPE: &str = "CpRpCp--:SwSwSwSw";

const fn level(shape: &'static str, required: f64, reward: Reward) -> LevelDefinition {
    LevelDefinition {
        shape,
        required,
        reward,
        throughput_only: false,
    }
}

/// `REGULAR_MODE_LEVELS`.
pub const REGULAR_MODE_LEVELS: [LevelDefinition; 26] = [
    level("CuCuCuCu", 30.0, Reward::CutterAndTrash),
    level("----CuCu", 40.0, Reward::NoReward),
    level("RuRuRuRu", 70.0, Reward::Balancer),
    level("RuRu----", 70.0, Reward::Rotator),
    level("Cu----Cu", 170.0, Reward::Tunnel),
    level("Cu------", 270.0, Reward::Painter),
    level("CrCrCrCr", 300.0, Reward::RotatorCcw),
    level("RbRb----", 480.0, Reward::Mixer),
    level("CpCpCpCp", 600.0, Reward::Merger),
    level("ScScScSc", 800.0, Reward::Stacker),
    level("CgScScCg", 1000.0, Reward::MinerChainable),
    level("CbCbCbRb:CwCwCwCw", 1000.0, Reward::Blueprints),
    level("RpRpRpRp:CwCwCwCw", 3800.0, Reward::UndergroundBeltTier2),
    LevelDefinition {
        shape: "--Cg----:--Cr----",
        required: 8.0,
        reward: Reward::BeltReader,
        throughput_only: true,
    },
    level("SrSrSrSr:CyCyCyCy", 10000.0, Reward::Storage),
    level("SrSrSrSr:CyCyCyCy:SwSwSwSw", 6000.0, Reward::CutterQuad),
    level("CbRbRbCb:CwCwCwCw:WbWbWbWb", 20000.0, Reward::PainterDouble),
    level("Sg----Sg:CgCgCgCg:--CyCy--", 20000.0, Reward::Rotator180),
    level(PREPAREMENT_SHAPE, 25000.0, Reward::Splitter),
    level(FINAL_GAME_SHAPE, 25000.0, Reward::WiresPainterAndLevers),
    level(
        "CrCwCrCw:CwCrCwCr:CrCwCrCw:CwCrCwCr",
        25000.0,
        Reward::Filter,
    ),
    level(
        "Cg----Cr:Cw----Cw:Sy------:Cy----Cy",
        25000.0,
        Reward::ConstantSignal,
    ),
    level("CcSyCcSy:SyCcSyCc:CcSyCcSy", 25000.0, Reward::Display),
    level(
        "CcRcCcRc:RwCwRwCw:Sr--Sw--:CyCyCyCy",
        25000.0,
        Reward::LogicGates,
    ),
    level(
        "Rg--Rg--:CwRwCwRw:--Rg--Rg",
        25000.0,
        Reward::VirtualProcessing,
    ),
    level(ROCKET_SHAPE, 50000.0, Reward::Freeplay),
];

/// The upgrade categories, in upstream's key order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpgradeId {
    Belt,
    Miner,
    Processors,
    Painting,
}

impl UpgradeId {
    pub const ALL: [UpgradeId; 4] = [
        UpgradeId::Belt,
        UpgradeId::Miner,
        UpgradeId::Processors,
        UpgradeId::Painting,
    ];

    pub fn name(self) -> &'static str {
        match self {
            UpgradeId::Belt => "belt",
            UpgradeId::Miner => "miner",
            UpgradeId::Processors => "processors",
            UpgradeId::Painting => "painting",
        }
    }

    pub fn from_name(name: &str) -> Option<UpgradeId> {
        UpgradeId::ALL.into_iter().find(|u| u.name() == name)
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// One shape cost of an upgrade tier.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeRequirement {
    pub shape: &'static str,
    pub amount: f64,
}

/// `TierRequirement`: the cost of buying one upgrade level.
#[derive(Debug, Clone, PartialEq)]
pub struct UpgradeTier {
    pub required: Vec<ShapeRequirement>,
    pub improvement: f64,
    pub exclude_previous: bool,
}

/// `findNiceValue(num)`: rounds a number to something nice to display.
pub fn find_nice_value(num: f64) -> f64 {
    if num > 1e8 {
        return num;
    }
    if num < 0.00001 {
        return 0.0;
    }
    let round_amount = if num > 50000.0 {
        10000.0
    } else if num > 20000.0 {
        5000.0
    } else if num > 5000.0 {
        1000.0
    } else if num > 2000.0 {
        500.0
    } else if num > 1000.0 {
        100.0
    } else if num > 100.0 {
        20.0
    } else if num > 20.0 {
        5.0
    } else {
        1.0
    };
    let nice_value = (num / round_amount).floor() * round_amount;
    if num >= 10.0 {
        return js_round(nice_value);
    }
    if num >= 1.0 {
        return js_round(nice_value * 10.0) / 10.0;
    }
    js_round(nice_value * 100.0) / 100.0
}

/// `findNiceIntegerValue(num)`.
pub fn find_nice_integer_value(num: f64) -> f64 {
    find_nice_value(num).ceil()
}

/// `tierGrowth`.
const TIER_GROWTH: f64 = 2.5;

/// The hand-written tiers of each category (`required` and
/// `excludePrevious`), before generation.
fn base_tiers(id: UpgradeId) -> Vec<(Vec<(&'static str, f64)>, bool)> {
    let fixed: Vec<(&'static str, f64)> = match id {
        UpgradeId::Belt => vec![
            ("CuCuCuCu", 30.0),
            ("--CuCu--", 500.0),
            ("CpCpCpCp", 1000.0),
            ("SrSrSrSr:CyCyCyCy", 6000.0),
            ("SrSrSrSr:CyCyCyCy:SwSwSwSw", 25000.0),
        ],
        UpgradeId::Miner => vec![
            ("RuRuRuRu", 300.0),
            ("Cu------", 800.0),
            ("ScScScSc", 3500.0),
            ("CwCwCwCw:WbWbWbWb", 23000.0),
            ("CbRbRbCb:CwCwCwCw:WbWbWbWb", 50000.0),
        ],
        UpgradeId::Processors => vec![
            ("SuSuSuSu", 500.0),
            ("RuRu----", 600.0),
            ("CgScScCg", 3500.0),
            ("CwCrCwCr:SgSgSgSg", 25000.0),
            ("WrRgWrRg:CwCrCwCr:SgSgSgSg", 50000.0),
        ],
        UpgradeId::Painting => vec![
            ("RbRb----", 600.0),
            ("WrWrWrWr", 3800.0),
            ("RpRpRpRp:CwCwCwCw", 6500.0),
            ("WpWpWpWp:CwCwCwCw:WpWpWpWp", 25000.0),
            ("WpWpWpWp:CwCwCwCw:WpWpWpWp:CwCwCwCw", 50000.0),
        ],
    };
    let mut tiers: Vec<(Vec<(&'static str, f64)>, bool)> =
        fixed.into_iter().map(|r| (vec![r], false)).collect();
    tiers.push((vec![(PREPAREMENT_SHAPE, 25000.0)], true));
    tiers.push((
        vec![(PREPAREMENT_SHAPE, 25000.0), (FINAL_GAME_SHAPE, 50000.0)],
        true,
    ));
    for i in 0..NUM_ENDGAME_UPGRADES {
        let i = i as f64;
        tiers.push((
            vec![
                (PREPAREMENT_SHAPE, 30000.0 + i * 10000.0),
                (FINAL_GAME_SHAPE, 20000.0 + i * 5000.0),
                (ROCKET_SHAPE, 20000.0 + i * 5000.0),
            ],
            true,
        ));
    }
    tiers
}

/// `fixedImprovements` before the endgame ones are appended.
const FIXED_IMPROVEMENTS: [f64; 7] = [0.5, 0.5, 1.0, 1.0, 2.0, 1.0, 1.0];
/// `numEndgameUpgrades`.
const NUM_ENDGAME_UPGRADES: usize = 1000 - FIXED_IMPROVEMENTS.len() - 1;

fn improvement(i: usize) -> f64 {
    if i < FIXED_IMPROVEMENTS.len() {
        return FIXED_IMPROVEMENTS[i];
    }
    let i = i - FIXED_IMPROVEMENTS.len();
    if i < 20 {
        0.1
    } else if i < 50 {
        0.05
    } else if i < 100 {
        0.025
    } else {
        0.0125
    }
}

fn generate_tiers(id: UpgradeId) -> Vec<UpgradeTier> {
    let mut out = Vec::new();
    // `currentTierRequirements`. Upstream keeps growing (and re-rounding) it
    // for every tier, but it is only ever read by tiers without
    // `excludePrevious`, and every tier from the first excluding one on
    // excludes, so it can stop growing there without changing any result.
    let mut current: Vec<(&'static str, f64)> = Vec::new();
    let mut growing = true;
    for (i, (original, exclude_previous)) in base_tiers(id).into_iter().enumerate() {
        let mut required = Vec::new();
        if !exclude_previous {
            assert!(
                growing,
                "a tier after an excluding one includes previous costs"
            );
            required.extend(current.iter().copied());
        } else {
            growing = false;
        }
        required.extend(original.iter().copied());
        if growing {
            current.extend(original.iter().copied());
            for req in &mut current {
                req.1 = find_nice_integer_value(req.1 * TIER_GROWTH);
            }
        }
        out.push(UpgradeTier {
            required: required
                .into_iter()
                .map(|(shape, amount)| ShapeRequirement { shape, amount })
                .collect(),
            improvement: improvement(i),
            exclude_previous,
        });
    }
    out
}

/// `RegularGameMode.getUpgrades()`: every category's tiers (999 each),
/// indexed by [`UpgradeId::index`].
pub fn upgrades() -> &'static [Vec<UpgradeTier>; 4] {
    static UPGRADES: OnceLock<[Vec<UpgradeTier>; 4]> = OnceLock::new();
    UPGRADES.get_or_init(|| UpgradeId::ALL.map(generate_tiers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Shape;

    #[test]
    fn tables_are_valid_shapes() {
        for l in &REGULAR_MODE_LEVELS {
            assert!(Shape::is_valid_short_key(l.shape), "{}", l.shape);
        }
        for tiers in upgrades() {
            assert_eq!(tiers.len(), 999);
            for t in tiers {
                for r in &t.required {
                    assert!(Shape::is_valid_short_key(r.shape), "{}", r.shape);
                }
            }
        }
    }

    #[test]
    fn nice_values() {
        assert_eq!(find_nice_value(15669.0), 15000.0);
        assert_eq!(find_nice_integer_value(75.0), 75.0);
        assert_eq!(find_nice_value(3.2), 3.0);
        assert_eq!(find_nice_value(0.123), 0.0);
    }
}
