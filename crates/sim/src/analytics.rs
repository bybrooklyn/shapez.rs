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

    /// `getPastShapeRate(dataSource, definition, historyOffset)`: the count
    /// `offset` finished slices back (0 is the last finished one).
    pub fn past_shape_rate(&self, source: DataSource, key: &str, offset: usize) -> i64 {
        assert!(
            offset < STATISTICS_GRAPH_SLICES - 1,
            "Invalid slice offset: {offset}"
        );
        let slices = &self.history[source as usize];
        slices[slices.len() - 2 - offset].get(key)
    }

    /// `getCurrentShapeRatesRaw(dataSource)`: the last finished slice, plus
    /// every shape seen in the ten slices before it at 0, in the order a
    /// JS object would keep them.
    pub fn current_shape_rates_raw(&self, source: DataSource) -> CountMap {
        let slices = &self.history[source as usize];
        let mut values = slices[slices.len() - 2].clone();
        for i in 0..10 {
            let Some(past) = (slices.len() - 2)
                .checked_sub(i + 1)
                .and_then(|j| slices.get(j))
            else {
                continue;
            };
            for (key, _) in &past.entries {
                values.add(key, 0);
            }
        }
        values
    }

    /// `update()`, called by the game loop once per frame after the ticks.
    pub fn update(&mut self, now: f64, stored_shapes: &CountMap) {
        if now - self.last_analytics_slice > ANALYTICS_SLICE_DURATION_SECONDS {
            self.last_analytics_slice = now;
            self.start_new_slice(stored_shapes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_read_the_finished_slices() {
        let mut a = ProductionAnalytics::new(&CountMap::default());
        // Slice k gets "A" k times; "B" only in an old slice; "C" now.
        a.history[DataSource::Produced as usize]
            .back_mut()
            .unwrap()
            .add("B", 4);
        for k in 1..=12 {
            a.start_new_slice(&CountMap::default());
            a.history[DataSource::Produced as usize]
                .back_mut()
                .unwrap()
                .add("A", k);
        }
        a.history[DataSource::Produced as usize]
            .back_mut()
            .unwrap()
            .add("C", 1);
        a.start_new_slice(&CountMap::default());
        assert_eq!(a.past_shape_rate(DataSource::Produced, "A", 0), 12);
        assert_eq!(a.past_shape_rate(DataSource::Produced, "A", 3), 9);
        // "B" was 12 slices back, past the ten getCurrentShapeRatesRaw looks
        // at; "C" is in the last finished slice, before "A".
        let raw = a.current_shape_rates_raw(DataSource::Produced);
        assert_eq!(raw.entries, vec![("A".to_owned(), 12), ("C".to_owned(), 1)]);
        a.start_new_slice(&CountMap::default());
        let raw = a.current_shape_rates_raw(DataSource::Produced);
        assert_eq!(raw.entries, vec![("A".to_owned(), 0), ("C".to_owned(), 0)]);
    }
}
