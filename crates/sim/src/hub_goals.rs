//! The hub's goals, rewards and upgrades, and the speeds derived from the
//! upgrades: upstream `hub_goals.js` (`HubGoals`).
//!
//! Every speed is computed with upstream's operations in upstream's order so
//! the results are bit-identical. The level and upgrade tables live in
//! [`crate::levels`].

use crate::analytics::{CountMap, DataSource, ProductionAnalytics};
use crate::color::Color;
use crate::item_processor::ProcessorType;
use crate::levels::{REGULAR_MODE_LEVELS, Reward, UpgradeId, upgrades};
use crate::rng::Rng;
use crate::shape::{Layer, Part, Shape, SubShape};

/// `globalConfig.beltSpeedItemsPerSecond`.
pub const BELT_SPEED_ITEMS_PER_SECOND: f64 = 2.0;

/// `globalConfig.minerSpeedItemsPerSecond` (computed upstream as
/// `beltSpeedItemsPerSecond / 5`).
pub const MINER_SPEED_ITEMS_PER_SECOND: f64 = BELT_SPEED_ITEMS_PER_SECOND / 5.0;

/// `upgradeImprovements`: the speed multiplier of each upgrade category.
/// A fresh game has 1 everywhere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Improvements {
    pub belt: f64,
    pub miner: f64,
    pub processors: f64,
    pub painting: f64,
    /// `gameMode.throughputDoesNotMatter()` (puzzles): fixed speeds,
    /// `puzzleModeSpeed` times the base, whatever the upgrades.
    pub puzzle: bool,
}

impl Default for Improvements {
    fn default() -> Self {
        Improvements {
            belt: 1.0,
            miner: 1.0,
            processors: 1.0,
            painting: 1.0,
            puzzle: false,
        }
    }
}

/// `globalConfig.buildingSpeeds[type]`.
pub fn building_speed(t: ProcessorType) -> f64 {
    match t {
        ProcessorType::Cutter | ProcessorType::CutterQuad => 1.0 / 4.0,
        ProcessorType::Rotator | ProcessorType::RotatorCcw | ProcessorType::Rotator180 => 1.0, // upstream writes 1 / 1
        ProcessorType::Painter => 1.0 / 6.0,
        ProcessorType::PainterDouble => 1.0 / 8.0,
        ProcessorType::PainterQuad => 1.0 / 2.0,
        ProcessorType::Mixer => 1.0 / 5.0,
        ProcessorType::Stacker => 1.0 / 8.0,
        ProcessorType::Balancer
        | ProcessorType::Trash
        | ProcessorType::Hub
        | ProcessorType::Reader
        | ProcessorType::Goal => {
            panic!("{} has no building speed", t.name())
        }
    }
}

impl Improvements {
    /// `getBeltBaseSpeed()` (items per second; regular game mode).
    pub fn belt_base_speed(&self) -> f64 {
        if self.puzzle {
            return BELT_SPEED_ITEMS_PER_SECOND * crate::puzzle::PUZZLE_MODE_SPEED;
        }
        BELT_SPEED_ITEMS_PER_SECOND * self.belt
    }

    /// `getUndergroundBeltBaseSpeed()`.
    pub fn underground_belt_base_speed(&self) -> f64 {
        if self.puzzle {
            return BELT_SPEED_ITEMS_PER_SECOND * crate::puzzle::PUZZLE_MODE_SPEED;
        }
        BELT_SPEED_ITEMS_PER_SECOND * self.belt
    }

    /// `getMinerBaseSpeed()`.
    pub fn miner_base_speed(&self) -> f64 {
        if self.puzzle {
            return MINER_SPEED_ITEMS_PER_SECOND * crate::puzzle::PUZZLE_MODE_SPEED;
        }
        MINER_SPEED_ITEMS_PER_SECOND * self.miner
    }

    /// `getProcessorBaseSpeed(type)` for the processor types ported so far.
    pub fn processor_base_speed(&self, t: ProcessorType) -> f64 {
        if self.puzzle {
            return BELT_SPEED_ITEMS_PER_SECOND * crate::puzzle::PUZZLE_MODE_SPEED * 10.0;
        }
        match t {
            ProcessorType::Trash | ProcessorType::Hub | ProcessorType::Goal => 1e30,
            ProcessorType::Balancer => BELT_SPEED_ITEMS_PER_SECOND * self.belt * 2.0,
            ProcessorType::Reader => BELT_SPEED_ITEMS_PER_SECOND * self.belt,
            ProcessorType::Mixer
            | ProcessorType::Painter
            | ProcessorType::PainterDouble
            | ProcessorType::PainterQuad => {
                BELT_SPEED_ITEMS_PER_SECOND * self.painting * building_speed(t)
            }
            ProcessorType::Cutter
            | ProcessorType::CutterQuad
            | ProcessorType::Rotator
            | ProcessorType::RotatorCcw
            | ProcessorType::Rotator180
            | ProcessorType::Stacker => {
                BELT_SPEED_ITEMS_PER_SECOND * self.processors * building_speed(t)
            }
        }
    }

    /// The multiplier of one category.
    pub fn get(&self, id: UpgradeId) -> f64 {
        match id {
            UpgradeId::Belt => self.belt,
            UpgradeId::Miner => self.miner,
            UpgradeId::Processors => self.processors,
            UpgradeId::Painting => self.painting,
        }
    }

    pub fn get_mut(&mut self, id: UpgradeId) -> &mut f64 {
        match id {
            UpgradeId::Belt => &mut self.belt,
            UpgradeId::Miner => &mut self.miner,
            UpgradeId::Processors => &mut self.processors,
            UpgradeId::Painting => &mut self.painting,
        }
    }

    /// Sets one category by its upstream key ("belt", "miner",
    /// "processors", "painting").
    pub fn set(&mut self, key: &str, value: f64) -> bool {
        match key {
            "belt" => self.belt = value,
            "miner" => self.miner = value,
            "processors" => self.processors = value,
            "painting" => self.painting = value,
            _ => return false,
        }
        true
    }
}

/// `currentGoal`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goal {
    pub definition: Shape,
    pub required: f64,
    pub reward: Reward,
    pub throughput_only: bool,
}

/// `HubGoals` (minus `upgradeImprovements`, which is [`Improvements`] and
/// lives on the world because every system reads it).
#[derive(Debug, Clone, PartialEq)]
pub struct HubGoals {
    /// The story level (1-based; freeplay after 26).
    pub level: u64,
    /// `gainedRewards`: a JS `Set`, in insertion order.
    pub gained_rewards: Vec<Reward>,
    /// `storedShapes`: shape hash -> amount delivered and not spent.
    pub stored_shapes: CountMap,
    /// `upgradeLevels`, indexed by [`UpgradeId::index`].
    pub upgrade_levels: [u64; 4],
    pub current_goal: Goal,
    /// `getLevelDefinitions().length < 1` (puzzles): every reward counts as
    /// unlocked.
    pub no_story: bool,
}

impl HubGoals {
    /// `new HubGoals(root)` for a regular game on a map with `seed`.
    pub fn new(seed: i64) -> HubGoals {
        let mut goals = HubGoals {
            level: 1,
            gained_rewards: Vec::new(),
            stored_shapes: CountMap::default(),
            upgrade_levels: [0; 4],
            current_goal: Goal {
                definition: Shape::EMPTY,
                required: 0.0,
                reward: Reward::NoReward,
                throughput_only: false,
            },
            no_story: false,
        };
        goals.compute_next_goal(seed);
        goals
    }

    /// `isEndOfDemoReached()`: never, since freeplay is available.
    pub fn is_end_of_demo_reached(&self) -> bool {
        false
    }

    /// `getShapesStored(definition)`.
    pub fn shapes_stored(&self, definition: &Shape) -> i64 {
        self.stored_shapes.get(&definition.to_short_key())
    }

    /// `getCurrentGoalDelivered()`: shapes stored, or for throughput goals
    /// the delivery rate (per second) of the last finished slice.
    pub fn current_goal_delivered(&self, analytics: &ProductionAnalytics) -> f64 {
        if self.current_goal.throughput_only {
            return analytics
                .current_shape_rate_raw(DataSource::Delivered, &self.current_goal.definition)
                as f64
                / crate::analytics::ANALYTICS_SLICE_DURATION_SECONDS;
        }
        self.shapes_stored(&self.current_goal.definition) as f64
    }

    /// `getUpgradeLevel(upgradeId)`.
    pub fn upgrade_level(&self, id: UpgradeId) -> u64 {
        self.upgrade_levels[id.index()]
    }

    /// `isRewardUnlocked(reward)`.
    pub fn is_reward_unlocked(&self, reward: Reward) -> bool {
        self.no_story || self.gained_rewards.contains(&reward)
    }

    /// `handleDefinitionDelivered(definition)`: what the hub does with every
    /// shape it receives.
    pub fn handle_definition_delivered(
        &mut self,
        definition: &Shape,
        analytics: &mut ProductionAnalytics,
        seed: i64,
    ) {
        let hash = definition.to_short_key();
        self.stored_shapes.add(&hash, 1);
        // signals.shapeDelivered
        analytics.on_shape_delivered(&hash);
        if self.current_goal_delivered(analytics) >= self.current_goal.required
            && !self.is_end_of_demo_reached()
        {
            self.on_goal_completed(seed);
        }
    }

    /// `computeNextGoal()`.
    pub fn compute_next_goal(&mut self, seed: i64) {
        let story_index = (self.level - 1) as usize;
        if let Some(level) = REGULAR_MODE_LEVELS.get(story_index) {
            self.current_goal = Goal {
                definition: Shape::parse(level.shape).expect("level shapes are valid"),
                required: level.required,
                reward: level.reward,
                throughput_only: level.throughput_only,
            };
            return;
        }
        let required = f64::min(200.0, (4.0 + (self.level as f64 - 27.0) * 0.25).floor());
        self.current_goal = Goal {
            definition: self.compute_freeplay_shape(self.level, seed),
            required,
            reward: Reward::NoRewardFreeplay,
            throughput_only: true,
        };
    }

    /// `onGoalCompleted()`.
    pub fn on_goal_completed(&mut self, seed: i64) {
        let reward = self.current_goal.reward;
        if !self.gained_rewards.contains(&reward) {
            self.gained_rewards.push(reward);
        }
        self.level += 1;
        self.compute_next_goal(seed);
        // (signals.storyGoalCompleted: UI only.)
    }

    /// `isFreePlay()`.
    pub fn is_free_play(&self) -> bool {
        self.level >= REGULAR_MODE_LEVELS.len() as u64
    }

    /// `canUnlockUpgrade(upgradeId)`.
    pub fn can_unlock_upgrade(&self, id: UpgradeId) -> bool {
        let tiers = &upgrades()[id.index()];
        let Some(tier) = tiers.get(self.upgrade_level(id) as usize) else {
            return false;
        };
        tier.required
            .iter()
            .all(|r| self.stored_shapes.get(r.shape) as f64 >= r.amount)
    }

    /// `getAvailableUpgradeCount()`.
    pub fn available_upgrade_count(&self) -> usize {
        UpgradeId::ALL
            .into_iter()
            .filter(|&id| self.can_unlock_upgrade(id))
            .count()
    }

    /// `tryUnlockUpgrade(upgradeId)`: pays for and applies the next tier.
    pub fn try_unlock_upgrade(&mut self, id: UpgradeId, improvements: &mut Improvements) -> bool {
        if !self.can_unlock_upgrade(id) {
            return false;
        }
        let tier = &upgrades()[id.index()][self.upgrade_level(id) as usize];
        for r in &tier.required {
            // Upstream subtracts without checking the key is a hash.
            self.stored_shapes.add(r.shape, -(r.amount as i64));
        }
        self.upgrade_levels[id.index()] += 1;
        *improvements.get_mut(id) += tier.improvement;
        true
    }

    /// `generateRandomColorSet(rng, allowUncolored)`.
    fn generate_random_color_set(rng: &mut Rng, allow_uncolored: bool) -> Vec<Color> {
        const COLOR_WHEEL: [Color; 8] = [
            Color::Red,
            Color::Yellow,
            Color::Green,
            Color::Cyan,
            Color::Blue,
            Color::Purple,
            Color::Red,
            Color::Yellow,
        ];
        let universal: &[Color] = if allow_uncolored {
            &[Color::White, Color::Uncolored]
        } else {
            &[Color::White]
        };
        let index = rng.next_int_range(0.0, (COLOR_WHEEL.len() - 2) as f64) as usize;
        let mut picked = COLOR_WHEEL[index..index + 3].to_vec();
        picked.push(*rng.choice(universal));
        picked
    }

    /// `computeFreeplayShape(level)`: the seeded random freeplay goal.
    pub fn compute_freeplay_shape(&self, level: u64, seed: i64) -> Shape {
        // clamp(this.level / 25, 2, 4); the loop runs while i < layerCount.
        // Upstream: Math.max(2, Math.min(4, level / 25)); same as clamp for finite values.
        let layer_count = (self.level as f64 / 25.0).clamp(2.0, 4.0);
        let mut rng = Rng::new(&format!("{seed}/{level}"));
        let colors = Self::generate_random_color_set(&mut rng, level > 35);

        let mut available = vec![SubShape::Rect, SubShape::Circle, SubShape::Star];
        let symmetry: &[&[usize]] = if rng.next_f64() < 0.5 {
            available.push(SubShape::Windmill);
            &[&[0, 2], &[1, 3]]
        } else {
            const SYMMETRIES: [&[&[usize]]; 4] = [
                &[&[0, 3], &[1, 2]],
                &[&[0, 1], &[2, 3]],
                &[&[0, 2], &[1], &[3]],
                &[&[1, 3], &[0], &[2]],
            ];
            rng.choice(&SYMMETRIES)
        };

        let mut layers: Vec<Layer> = Vec::new();
        let mut any_is_missing_two = false;
        let mut i = 0.0;
        while i < layer_count {
            let mut layer: Layer = [None; 4];
            for group in symmetry {
                let sub = *rng.choice(&available);
                let color = *rng.choice(&colors);
                for &quad in *group {
                    layer[quad] = Some(Part::new(sub, color));
                }
            }
            if level > 75 && rng.next_f64() > 0.95 && !any_is_missing_two {
                layer[rng.next_int_range(0.0, 4.0) as usize] = None;
                any_is_missing_two = true;
            }
            layers.push(layer);
            i += 1.0;
        }
        Shape::from_layers(&layers)
    }
}
