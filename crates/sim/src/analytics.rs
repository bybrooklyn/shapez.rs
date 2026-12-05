//! Production statistics: upstream `production_analytics.js`
//! (`ProductionAnalytics`).
//!
//! Three histories (`produced`, `stored`, `delivered`) of 100 time slices
//! each, one slice per `analyticsSliceDurationSeconds` (10 s in release
//! builds). The current slice is the last one; rates are read from the one
//! before it. This is simulation state, not just UI: throughput goals
//! (level 14 and all of freeplay) are judged by the `delivered` rate.

use std::collections::VecDeque;

use crate::item::Item;
use crate::shape::Shape;

/// `globalConfig.statisticsGraphSlices`.
pub const STATISTICS_GRAPH_SLICES: usize = 100;
/// `globalConfig.analyticsSliceDurationSeconds` (release builds).
pub const ANALYTICS_SLICE_DURATION_SECONDS: f64 = 10.0;

/// A JS object used as a counter map (`{ [shapeHash]: count }`): keys keep
/// insertion order, as JS objects do for non-numeric keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CountMap {
    pub entries: Vec<(String, i64)>,
}

impl CountMap {
    /// `map[key] || 0`.
    pub fn get(&self, key: &str) -> i64 {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0, |(_, v)| *v)
    }

    /// `map[key] = (map[key] || 0) + amount`.
    pub fn add(&mut self, key: &str, amount: i64) {
        if let Some(entry) = self.entries.iter_mut().find(|(k, _)| k == key) {
            entry.1 += amount;
        } else {
            self.entries.push((key.to_owned(), amount));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// `enumAnalyticsDataSource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataSource {
    Produced,
    Stored,
    Delivered,
}

impl DataSource {
    pub const ALL: [DataSource; 3] = [
        DataSource::Produced,
        DataSource::Stored,
        DataSource::Delivered,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DataSource::Produced => "produced",
            DataSource::Stored => "stored",
            DataSource::Delivered => "delivered",
        }
    }
}

/// `ProductionAnalytics`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductionAnalytics {
    /// `history[source]`, indexed by `DataSource as usize`.
    pub history: [VecDeque<CountMap>; 3],
    /// `lastAnalyticsSlice` (game seconds).
    pub last_analytics_slice: f64,
    /// How many slices were ever started (not saved upstream; names slices
    /// for tests).
    pub slices_started: u64,
}

impl ProductionAnalytics {
    /// `new ProductionAnalytics(root)`: 100 slices, `stored` ones copying
    /// the hub's current storage.
    pub fn new(stored_shapes: &CountMap) -> ProductionAnalytics {
        let mut analytics = ProductionAnalytics {
            history: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
            last_analytics_slice: 0.0,
            slices_started: 0,
        };
        for _ in 0..STATISTICS_GRAPH_SLICES {
            analytics.start_new_slice(stored_shapes);
        }
        analytics
    }

    /// `onShapeDelivered(definition)`.
    pub fn on_shape_delivered(&mut self, hash: &str) {
        let entry = &mut self.history[DataSource::Delivered as usize];
        entry.back_mut().expect("always 100 slices").add(hash, 1);
    }

    /// `onItemProduced(item)`: only shapes are counted.
    pub fn on_item_produced(&mut self, item: &Item) {
        if let Item::Shape(shape) = item {
            let entry = &mut self.history[DataSource::Produced as usize];
            entry
                .back_mut()
                .expect("always 100 slices")
                .add(&shape.to_short_key(), 1);
        }
    }

    /// `startNewSlice()`.
    pub fn start_new_slice(&mut self, stored_shapes: &CountMap) {
        self.slices_started += 1;
        for source in DataSource::ALL {
            let history = &mut self.history[source as usize];
            history.push_back(if source == DataSource::Stored {
                stored_shapes.clone()
            } else {
                CountMap::default()
            });
            while history.len() > STATISTICS_GRAPH_SLICES {
                history.pop_front();
            }
        }
    }

    /// `getCurrentShapeRateRaw(dataSource, definition)`: the count in the
    /// last *finished* slice.
    pub fn current_shape_rate_raw(&self, source: DataSource, definition: &Shape) -> i64 {
        let slices = &self.history[source as usize];
        slices[slices.len() - 2].get(&definition.to_short_key())
    }

    /// `update()`, called by the game loop once per frame after the ticks.
    pub fn update(&mut self, now: f64, stored_shapes: &CountMap) {
        if now - self.last_analytics_slice > ANALYTICS_SLICE_DURATION_SECONDS {
            self.last_analytics_slice = now;
            self.start_new_slice(stored_shapes);
        }
    }
}
