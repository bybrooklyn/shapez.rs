//! Upgrade levels and the speeds derived from them: the speed methods of
//! upstream `hub_goals.js` (`HubGoals`).
//!
//! Only the speed side of `HubGoals` is simulation logic needed by the
//! systems ported so far. Levels, goals and rewards come with the hub.
//! Every speed is computed with upstream's operations in upstream's order so
//! the results are bit-identical.

use crate::item_processor::ProcessorType;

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
}

impl Default for Improvements {
    fn default() -> Self {
        Improvements {
            belt: 1.0,
            miner: 1.0,
            processors: 1.0,
            painting: 1.0,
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
        ProcessorType::Balancer => panic!("balancer has no building speed"),
    }
}

impl Improvements {
    /// `getBeltBaseSpeed()` (items per second; regular game mode).
    pub fn belt_base_speed(&self) -> f64 {
        BELT_SPEED_ITEMS_PER_SECOND * self.belt
    }

    /// `getUndergroundBeltBaseSpeed()`.
    pub fn underground_belt_base_speed(&self) -> f64 {
        BELT_SPEED_ITEMS_PER_SECOND * self.belt
    }

    /// `getMinerBaseSpeed()`.
    pub fn miner_base_speed(&self) -> f64 {
        MINER_SPEED_ITEMS_PER_SECOND * self.miner
    }

    /// `getProcessorBaseSpeed(type)` for the processor types ported so far.
    pub fn processor_base_speed(&self, t: ProcessorType) -> f64 {
        match t {
            ProcessorType::Balancer => BELT_SPEED_ITEMS_PER_SECOND * self.belt * 2.0,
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
