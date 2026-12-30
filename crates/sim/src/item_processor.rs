//! Item processors: upstream `components/item_processor.js` and
//! `systems/item_processor.js`, for the processor types whose buildings are
//! ported (balancer, cutter, quad cutter, the three rotators, stacker,
//! trash, mixer, the painters, the hub and the belt reader). The goal
//! acceptor belongs to the puzzle mode.
//!
//! How a processor works, per upstream: items are taken into numbered input
//! slots (one item per acceptor slot). Once enough have arrived
//! (`inputsPerCharge`) a *charge* starts: the handler computes the outputs
//! immediately and the charge then waits `1 / speed` seconds. At most two
//! charges are in flight. When the first one has run out of time and nothing
//! is still waiting to be ejected, its outputs are queued for ejection, and
//! every tick the queue is offered to the ejector slots. Time a charge
//! overshoots (because ticks are discrete) is kept as `bonusTime` and taken
//! off the next charge, so throughput doesn't depend on the tick rate.

use crate::color::Color;
use crate::entity::PathId;
use crate::inline_vec::InlineVec;
use crate::item::Item;
use crate::world::World;

/// `MAX_QUEUED_CHARGES`.
pub const MAX_QUEUED_CHARGES: usize = 2;

/// `enumItemProcessorTypes` (the ported subset; the names are upstream's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessorType {
    Balancer,
    Cutter,
    CutterQuad,
    Rotator,
    RotatorCcw,
    Rotator180,
    Stacker,
    Mixer,
    Painter,
    PainterDouble,
    PainterQuad,
    Trash,
    Hub,
    Reader,
    /// The puzzle goal acceptor.
    Goal,
}

impl ProcessorType {
    pub fn name(self) -> &'static str {
        match self {
            ProcessorType::Balancer => "balancer",
            ProcessorType::Cutter => "cutter",
            ProcessorType::CutterQuad => "cutterQuad",
            ProcessorType::Rotator => "rotator",
            ProcessorType::RotatorCcw => "rotatorCCW",
            ProcessorType::Rotator180 => "rotator180",
            ProcessorType::Stacker => "stacker",
            ProcessorType::Mixer => "mixer",
            ProcessorType::Painter => "painter",
            ProcessorType::PainterDouble => "painterDouble",
            ProcessorType::PainterQuad => "painterQuad",
            ProcessorType::Trash => "trash",
            ProcessorType::Hub => "hub",
            ProcessorType::Goal => "goal",
            ProcessorType::Reader => "reader",
        }
    }
}

/// `enumItemProcessorRequirements`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessingRequirement {
    /// The quad painter only paints the quadrants whose wire input is on.
    PainterQuad,
}

impl ProcessingRequirement {
    pub fn name(self) -> &'static str {
        match self {
            ProcessingRequirement::PainterQuad => "painterQuad",
        }
    }
}

/// An output item of a charge (`ProducedItem`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutItem {
    pub item: Item,
    /// Must go to exactly this ejector slot.
    pub required_slot: Option<u8>,
    /// Should go to this slot, or else to the first free one.
    pub preferred_slot: Option<u8>,
    /// Not counted in production statistics.
    pub do_not_track: bool,
}

impl crate::inline_vec::Blank for OutItem {
    const BLANK: OutItem = OutItem {
        item: Item::Boolean(false),
        required_slot: None,
        preferred_slot: None,
        do_not_track: false,
    };
}

impl OutItem {
    fn plain(item: Item) -> OutItem {
        OutItem {
            item,
            required_slot: None,
            preferred_slot: None,
            do_not_track: false,
        }
    }
}

/// The most items one charge puts out (the quad cutter's four).
pub const MAX_CHARGE_OUTPUTS: usize = 4;

/// A charge's output items, in place.
pub type Outputs = InlineVec<OutItem, MAX_CHARGE_OUTPUTS>;

/// An ongoing charge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Charge {
    pub items: Outputs,
    pub remaining_time: f64,
}

/// `ItemProcessorComponent`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemProcessor {
    pub processor_type: ProcessorType,
    pub processing_requirement: Option<ProcessingRequirement>,
    pub inputs_per_charge: usize,
    /// `nextOutputSlot` (used by the balancer; saved in savegames).
    pub next_output_slot: u64,
    /// `inputSlots`: a JS `Map<slotIndex, item>`, kept in insertion order.
    pub input_slots: Vec<(usize, Item)>,
    pub input_count: usize,
    /// The charges, first the one being worked on; its time left is
    /// [`ItemProcessor::first_remaining`] (see [`ItemProcessor::charges`]).
    ongoing_charges: Vec<Charge>,
    /// The first charge's remaining time, kept in the processor itself so
    /// the update reads the charge list only when a charge ends.
    first_remaining: f64,
    pub bonus_time: f64,
    pub queued_ejects: Vec<OutItem>,
    /// The belt paths asleep until this processor empties its inputs: the
    /// only change that can make it take an item it refused (see
    /// [`ItemProcessor::accepts_by_slot_alone`]). Not game state.
    pub waiting: Waiting,
    /// Where its ejector's row was last found.
    pub ejector_row: crate::entity::RowCache,
}

/// [`ItemProcessor::waiting`]: bookkeeping that two equal processors may
/// differ in, so it never makes them unequal.
#[derive(Debug, Clone, Default)]
pub struct Waiting(pub Vec<PathId>);

impl PartialEq for Waiting {
    fn eq(&self, _: &Waiting) -> bool {
        true
    }
}

impl ItemProcessor {
    /// Whether this processor takes or refuses an item from its slot alone,
    /// whatever the item and the wires: so a refusal holds until
    /// [`ItemProcessor::clear_inputs`] runs.
    pub fn accepts_by_slot_alone(&self) -> bool {
        self.processing_requirement.is_none()
    }

    /// Empties the inputs (a charge started, or the building was reset),
    /// handing each belt path that waited for it to `wake`.
    pub fn clear_inputs(&mut self, mut wake: impl FnMut(PathId)) {
        self.input_slots.clear();
        self.input_count = 0;
        for id in self.waiting.0.drain(..) {
            wake(id);
        }
    }

    /// The ongoing charges, first the one being worked on, each with its
    /// remaining time.
    pub fn charges(&self) -> impl Iterator<Item = Charge> + '_ {
        self.ongoing_charges
            .iter()
            .enumerate()
            .map(|(i, c)| Charge {
                remaining_time: if i == 0 {
                    self.first_remaining
                } else {
                    c.remaining_time
                },
                ..*c
            })
    }

    /// How many charges are queued, the one being worked on included.
    pub fn charge_count(&self) -> usize {
        self.ongoing_charges.len()
    }

    /// Drops every charge (the building was reset).
    pub fn clear_charges(&mut self) {
        self.ongoing_charges.clear();
        self.first_remaining = 0.0;
    }

    /// Queues a charge (`ongoingCharges.push`).
    fn push_charge(&mut self, charge: Charge) {
        if self.ongoing_charges.is_empty() {
            self.first_remaining = charge.remaining_time;
        }
        self.ongoing_charges.push(charge);
    }

    /// Belt path `id` sleeps until the inputs are emptied.
    pub fn wait_for_inputs(&mut self, id: PathId) {
        if !self.waiting.0.contains(&id) {
            self.waiting.0.push(id);
        }
    }

    /// `new ItemProcessorComponent({ processorType, processingRequirement, inputsPerCharge })`.
    pub fn new(
        processor_type: ProcessorType,
        processing_requirement: Option<ProcessingRequirement>,
        inputs_per_charge: usize,
    ) -> ItemProcessor {
        ItemProcessor {
            processor_type,
            processing_requirement,
            inputs_per_charge,
            next_output_slot: 0,
            input_slots: Vec::new(),
            input_count: 0,
            ongoing_charges: Vec::new(),
            first_remaining: 0.0,
            bonus_time: 0.0,
            queued_ejects: Vec::new(),
            waiting: Waiting::default(),
            ejector_row: crate::entity::RowCache::default(),
        }
    }

    /// `inputSlots.get(slot)`.
    pub fn input(&self, slot: usize) -> Option<Item> {
        self.input_slots
            .iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, i)| *i)
    }

    /// `tryTakeItem(item, sourceSlot)`.
    pub fn try_take_item(&mut self, item: Item, source_slot: usize) -> bool {
        if matches!(
            self.processor_type,
            ProcessorType::Hub | ProcessorType::Trash | ProcessorType::Goal
        ) {
            // "Hub has special logic": any number of items, keyed by arrival.
            self.input_slots.push((self.input_count, item));
            self.input_count += 1;
            return true;
        }
        if self.input(source_slot).is_some() {
            return false;
        }
        self.input_slots.push((source_slot, item));
        self.input_count += 1;
        true
    }

    /// `ItemProcessorSystem.checkRequirements(entity, item, slotIndex)`.
    ///
    /// The quad painter accepts a color in slot `n` only while wire input
    /// `n - 1` carries a truthy value (`wire_inputs`, from
    /// [`crate::wires::WireSystem::truthy_inputs`]).
    pub fn check_requirements(
        &self,
        _item: &Item,
        slot_index: usize,
        wire_inputs: [bool; 4],
    ) -> bool {
        match self.processing_requirement {
            Some(ProcessingRequirement::PainterQuad) => {
                slot_index == 0 || wire_inputs[slot_index - 1]
            }
            None => true,
        }
    }

    /// `ItemProcessorSystem.canProcess(entity)`.
    pub fn can_process(&self, wire_inputs: [bool; 4]) -> bool {
        match self.processing_requirement {
            None => self.input_count >= self.inputs_per_charge,
            Some(ProcessingRequirement::PainterQuad) => {
                // The shape first; then at least one enabled quadrant, and
                // every enabled quadrant without a color must be empty.
                let Some(Item::Shape(shape)) = self.input(0) else {
                    return false;
                };
                if !wire_inputs.contains(&true) {
                    return false;
                }
                for (i, &enabled) in wire_inputs.iter().enumerate() {
                    if enabled
                        && self.input(1 + i).is_none()
                        && shape.layers().iter().any(|layer| layer[i].is_some())
                    {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// The type's handler (`process_CUTTER` and friends): computes the
    /// outputs of a charge from the input slots. `ejector_slots` is the
    /// number of ejector slots (the balancer distributes over them); shapes
    /// the hub receives are pushed to `delivered`.
    fn process(
        &mut self,
        ejector_slots: usize,
        delivered: &mut Vec<crate::shape::Shape>,
        cleared_last_items: &mut Vec<usize>,
    ) -> Outputs {
        let shape = |slot: usize| match self.input(slot) {
            Some(Item::Shape(s)) => s,
            other => panic!(
                "Input for {} is not a shape: {other:?}",
                self.processor_type.name()
            ),
        };
        let color = |slot: usize| match self.input(slot) {
            Some(Item::Color(c)) => c,
            other => panic!(
                "Input for {} is not a color: {other:?}",
                self.processor_type.name()
            ),
        };
        let mut out = Outputs::new();
        match self.processor_type {
            ProcessorType::Cutter | ProcessorType::CutterQuad => {
                let input = shape(0);
                // shapeActionCutHalf returns [right half, left half].
                let quadrants: &[&[usize]] = if self.processor_type == ProcessorType::Cutter {
                    &[&[2, 3], &[0, 1]]
                } else {
                    &[&[0], &[1], &[2], &[3]]
                };
                for (i, include) in quadrants.iter().enumerate() {
                    let part = input.clone_filtered_by_quadrants(include);
                    if part.is_entirely_empty() {
                        cleared_last_items.push(i);
                        continue;
                    }
                    out.push(OutItem {
                        required_slot: Some(i as u8),
                        ..OutItem::plain(Item::Shape(part))
                    });
                }
            }
            ProcessorType::Rotator => {
                out.push(OutItem::plain(Item::Shape(shape(0).clone_rotate_cw())))
            }
            ProcessorType::RotatorCcw => {
                out.push(OutItem::plain(Item::Shape(shape(0).clone_rotate_ccw())))
            }
            ProcessorType::Rotator180 => {
                out.push(OutItem::plain(Item::Shape(shape(0).clone_rotate_180())))
            }
            ProcessorType::Stacker => {
                let lower = shape(0);
                let upper = shape(1);
                out.push(OutItem::plain(Item::Shape(
                    lower.clone_and_stack_with(&upper),
                )));
            }
            ProcessorType::Mixer => {
                let (c1, c2) = (color(0), color(1));
                out.push(OutItem::plain(Item::Color(Color::mix(c1, c2))));
            }
            ProcessorType::Painter => {
                let s = shape(0);
                let c = color(1);
                out.push(OutItem::plain(Item::Shape(s.clone_and_paint_with(c))));
            }
            ProcessorType::PainterDouble => {
                let (s1, s2, c) = (shape(0), shape(1), color(2));
                out.push(OutItem::plain(Item::Shape(s1.clone_and_paint_with(c))));
                out.push(OutItem::plain(Item::Shape(s2.clone_and_paint_with(c))));
            }
            ProcessorType::PainterQuad => {
                let s = shape(0);
                let mut colors = [None; 4];
                for (i, c) in colors.iter_mut().enumerate() {
                    if let Some(Item::Color(col)) = self.input(i + 1) {
                        *c = Some(col);
                    }
                }
                out.push(OutItem::plain(Item::Shape(
                    s.clone_and_paint_with_4(colors),
                )));
            }
            ProcessorType::Balancer => {
                assert!(
                    ejector_slots > 0,
                    "To be a balancer, the building needs to have an ejector"
                );
                for i in 0..2 {
                    let Some(item) = self.input(i) else { continue };
                    let preferred = self.next_output_slot % ejector_slots as u64;
                    self.next_output_slot += 1;
                    out.push(OutItem {
                        item,
                        required_slot: None,
                        preferred_slot: Some(preferred as u8),
                        do_not_track: true,
                    });
                }
            }
            // The goal's work (process_GOAL) needs the world; see the update.
            ProcessorType::Trash | ProcessorType::Goal => {}
            ProcessorType::Reader => {
                // Passes the item through; the update tracks it.
                let item = self.input(0).expect("reader input");
                out.push(OutItem {
                    do_not_track: true,
                    ..OutItem::plain(item)
                });
            }
            ProcessorType::Hub => {
                for i in 0..self.input_count {
                    let Some(item) = self.input(i) else { continue };
                    let Item::Shape(shape) = item else {
                        panic!("hub received a non-shape: {item:?}");
                    };
                    delivered.push(shape);
                }
            }
        }
        out
    }
}

/// The rows of a table (machines, storages) whose step would change
/// nothing until something is done to them from outside: the step passes
/// them by. A machine sleeps when it holds finished items its ejector has
/// no free slot for, can't finish its charge (that waits for them), can't
/// start another, and reads no wires; a storage when it has nothing to
/// eject or no free slot to eject into, and its overlay and pins are as the
/// step would leave them. Either wakes when its ejector frees a slot, when
/// it is handed an item ([`World::wake_building`]), or when buildings are
/// cleared; rows move only when the table's generation changes, which
/// wakes them all. Bookkeeping: any two are equal.
#[derive(Clone, Default)]
pub struct Sleepers {
    generation: u64,
    asleep: Vec<bool>,
}

impl Sleepers {
    /// Wakes every row.
    pub(crate) fn clear(&mut self) {
        self.asleep.clear();
    }

    /// Fits the list to a table of `len` rows at `generation` (all awake if
    /// the rows moved).
    pub(crate) fn fit(&mut self, generation: u64, len: usize) {
        if self.generation != generation || self.asleep.len() != len {
            self.generation = generation;
            self.asleep.clear();
            self.asleep.resize(len, false);
        }
    }

    #[inline]
    pub(crate) fn is_asleep(&self, row: usize) -> bool {
        self.asleep[row]
    }

    #[inline]
    pub(crate) fn put_to_sleep(&mut self, row: usize) {
        self.asleep[row] = true;
    }

    #[inline]
    fn wake<T>(&mut self, table: &crate::entity::Table<T>, uid: crate::entity::EntityId) {
        if self.generation == table.generation()
            && let Some(row) = table.row(uid)
            && let Some(asleep) = self.asleep.get_mut(row)
        {
            *asleep = false;
        }
    }
}

impl std::fmt::Debug for Sleepers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sleepers")
    }
}

impl World {
    /// Wakes every machine and storage, so the next update runs them all:
    /// what the tick did before they could sleep (tests compare the two).
    /// The tick wakes them itself for everything the game does; call this
    /// after changing a machine, a storage or an ejector by hand (through
    /// `entities`) between ticks.
    pub fn machine_wake_all(&mut self) {
        self.processor_sleep.clear();
        self.storage_sleep.clear();
    }

    /// How many machines and how many storages sleep (for tests and
    /// profiling).
    pub fn machine_sleep_counts(&self) -> (usize, usize) {
        let count = |s: &Sleepers| s.asleep.iter().filter(|&&a| a).count();
        (count(&self.processor_sleep), count(&self.storage_sleep))
    }

    /// Wakes building `uid`'s machine or storage if it sleeps (see
    /// [`Sleepers`]).
    #[inline]
    pub(crate) fn wake_building(&mut self, uid: crate::entity::EntityId) {
        self.processor_sleep.wake(&self.entities.processors, uid);
        self.storage_sleep.wake(&self.entities.storages, uid);
    }

    /// `ItemProcessorSystem.update()`.
    pub(crate) fn item_processor_update(&mut self) {
        let delta_seconds = self.tickrate.delta_seconds;
        let seed = self.map.seed;
        let now = self.time.now();
        self.processor_sleep.fit(
            self.entities.processors.generation(),
            self.entities.processors.len(),
        );
        // Entities only come and go through placement and removal, never
        // during an update, so the list holds still.
        for row in 0..self.entities.processors.len() {
            if self.processor_sleep.is_asleep(row) {
                continue;
            }
            let crate::entity::SplitMut {
                mut entities,
                ejectors,
                processors,
                ..
            } = self.entities.split_mut();
            let (id, processor) = processors.at_mut(row);
            let ejector_row = processor
                .ejector_row
                .get(ejectors.generation(), || ejectors.row(id));
            // Nothing charging, nothing to eject, nothing in: nothing to do
            // (`can_process` needs an input either way).
            if processor.ongoing_charges.is_empty()
                && processor.queued_ejects.is_empty()
                && processor.input_count == 0
                && processor.inputs_per_charge > 0
            {
                continue;
            }

            if !processor.ongoing_charges.is_empty() {
                let remaining = &mut processor.first_remaining;
                if *remaining > 0.0 {
                    *remaining -= delta_seconds;
                    if *remaining < 0.0 {
                        processor.bonus_time += -*remaining;
                    }
                }
                if *remaining <= 0.0 && processor.queued_ejects.is_empty() {
                    let charge = processor.ongoing_charges.remove(0);
                    processor.queued_ejects.extend(charge.items);
                    processor.first_remaining = processor
                        .ongoing_charges
                        .first()
                        .map_or(0.0, |next| next.remaining_time);
                }
            }

            // Only the quad painter reads its wires (`can_process`).
            let wire_inputs = if processor.processing_requirement.is_some() {
                let entity = entities.get(id).expect("listed above");
                self.wires.truthy_inputs(entity.wired_pins().as_ref())
            } else {
                [false; 4]
            };
            if processor.ongoing_charges.len() < MAX_QUEUED_CHARGES
                && processor.can_process(wire_inputs)
            {
                // startNewCharge
                let ejector_slots = ejector_row.map_or(0, |r| ejectors.at(r).1.slots.len());
                let mut delivered = Vec::new();
                let mut cleared = Vec::new();
                let goal_item = (processor.processor_type == ProcessorType::Goal)
                    .then(|| processor.input(0))
                    .flatten();
                let items = processor.process(ejector_slots, &mut delivered, &mut cleared);
                if let Some(item) = goal_item {
                    // process_GOAL
                    let editor = self.mode.is_editor();
                    entities
                        .get_mut(id)
                        .expect("listed above")
                        .goal_acceptor_mut()
                        .expect("goal component")
                        .deliver(item, now, editor);
                }
                if processor.processor_type == ProcessorType::Reader {
                    // process_READER: track the item.
                    let reader = entities
                        .get_mut(id)
                        .expect("listed above")
                        .belt_reader_mut()
                        .expect("reader component");
                    reader.last_item_times.push(now);
                    reader.last_item = Some(items[0].item);
                }
                if let Some(ejector) = ejector_row.map(|r| ejectors.at_mut(r).1) {
                    for i in cleared {
                        ejector.slots[i].last_item = None;
                    }
                }
                for shape in &delivered {
                    self.hub_goals
                        .handle_definition_delivered(shape, &mut self.analytics, seed);
                }
                // Track produced items
                for out in &items {
                    if !out.do_not_track {
                        self.analytics.on_item_produced(&out.item);
                    }
                }
                let base_speed = self
                    .improvements
                    .processor_base_speed(processor.processor_type);
                let original_time = 1.0 / base_speed;
                let bonus_time_to_apply = f64::min(original_time, processor.bonus_time);
                let time_to_process = original_time - bonus_time_to_apply;
                processor.bonus_time -= bonus_time_to_apply;
                processor.push_charge(Charge {
                    items,
                    remaining_time: time_to_process,
                });
                processor.clear_inputs(|id| self.belts.wake(id));
            }

            if processor.queued_ejects.is_empty() {
                continue;
            }
            let ejector = ejectors
                .at_mut(ejector_row.expect("To eject items, the building needs to have an ejector"))
                .1;
            let mut j = 0;
            while j < processor.queued_ejects.len() {
                let OutItem {
                    item,
                    required_slot,
                    preferred_slot,
                    ..
                } = processor.queued_ejects[j];
                let required_slot = required_slot.map(usize::from);
                let preferred_slot = preferred_slot.map(usize::from);
                let slot = if let Some(required) = required_slot {
                    ejector.can_eject_on_slot(required).then_some(required)
                } else if let Some(preferred) = preferred_slot {
                    if ejector.can_eject_on_slot(preferred) {
                        Some(preferred)
                    } else {
                        ejector.first_free_slot()
                    }
                } else {
                    ejector.first_free_slot()
                };
                if let Some(slot) = slot {
                    assert!(ejector.try_eject(slot, item), "Failed to eject");
                    processor.queued_ejects.remove(j);
                } else {
                    j += 1;
                }
            }
            // Asleep until something changes for it (see `ProcessorSleep`).
            if !processor.queued_ejects.is_empty()
                && processor.processing_requirement.is_none()
                && (processor.ongoing_charges.is_empty() || processor.first_remaining <= 0.0)
                && !(processor.ongoing_charges.len() < MAX_QUEUED_CHARGES
                    && processor.can_process([false; 4]))
            {
                self.processor_sleep.put_to_sleep(row);
            }
        }
    }
}
