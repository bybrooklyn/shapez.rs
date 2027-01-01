//! A game's buildings and belt paths as blocks of bytes: what the save file
//! holds (`shapez_save::packed` compresses the blocks and puts them in a
//! file).
//!
//! [`World::snapshot`] copies what a save keeps of the game, and nothing
//! else, into those blocks. That is all a save does inside a frame; the rest
//! works on the blocks and never looks at the game again. On the desktop the
//! blocks are filled by several threads.
//!
//! A block is a few thousand buildings (or the belt paths holding a few
//! thousand belts and items) and reads on its own, so damage to one leaves
//! the others whole. Inside a block each field has a column of its own
//! (every building's x, then every y, ...), written as differences to the
//! building before: neighbours in a factory look alike, so the columns are
//! small and compress well. Buildings of one code and rotation share a
//! *kind*, which names the components they have saved data for.
//!
//! The numbers are exactly those of [`World::to_dump`]: `round4Digits`
//! leaves whole ten-thousandths, and that count is what a column holds.
//! [`World::from_snapshot`] therefore gives the game that
//! [`World::from_dump`] gives for the same save. It checks what `from_dump`
//! checks, and refuses (with no reason) whatever that would refuse;
//! [`Snapshot::to_dump`] then gives the dump, for the loader that explains
//! and repairs.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use super::dump::{self, MAX_COORDINATE, MAX_SAFE_INTEGER, SaveExtras};
use super::value::Value;
use crate::belt::BeltPath;
use crate::building::{BuildingCode, try_building_data};
use crate::color::Color;
use crate::entity::{Building, BuildingRef, EntityId};
use crate::geometry::{Direction, Rotation, TileRect, TileVec};
use crate::item::Item;
use crate::parallel::in_parallel;
use crate::shape::Shape;
use crate::wires::PendingFilterItem;
use crate::world::World;

/// The most buildings in a block.
const BLOCK_ENTITIES: usize = 4096;
/// How many blocks a load reads before it builds on them.
const BLOCKS_AT_ONCE: usize = 8;
/// A block of belt paths ends once it holds this many belts and items.
const BLOCK_PATH_PARTS: usize = 16384;
/// The most of anything a block may claim to hold, so that a damaged count
/// can't ask for all the memory there is.
const MAX_COUNT: u64 = 1 << 22;

/// Some of a list, as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// How many buildings or belt paths it holds.
    pub count: u32,
    pub bytes: Vec<u8>,
}

/// What a save keeps of a game.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The dump with its two long lists empty.
    pub head: Value,
    /// `entities`, in order.
    pub entities: Vec<Block>,
    /// `beltPaths`, in order.
    pub belt_paths: Vec<Block>,
}

/// Why a block can't be read.
pub type BlockError = &'static str;
type Result<T> = std::result::Result<T, BlockError>;

const CUT: BlockError = "the data ends too early";
const BAD: BlockError = "the data makes no sense";

// ----------------------------------------------------------------- numbers

fn put_uint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

fn unzigzag(n: u64) -> i64 {
    (n >> 1) as i64 ^ -((n & 1) as i64)
}

/// How a game's numbers become a save's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Numbers {
    /// `round4Digits`, as a save does.
    Round,
    /// Left as they are: they come from a save already (rounding one again
    /// can move it by a ten-thousandth).
    Keep,
}

/// A saved number as a count of ten-thousandths, or as itself where it isn't
/// one (which no save of a real game has).
fn ten_thousandths(n: f64, numbers: Numbers) -> std::result::Result<i64, f64> {
    let scaled = n * 10000.0;
    // (Not for a NaN either.)
    let whole = scaled.abs() <= MAX_SAFE_INTEGER - 1.0;
    match numbers {
        Numbers::Round if whole => {
            // `floor`, which is a call on most desktops, by hand.
            let count = scaled as i64;
            Ok(count - i64::from(count as f64 > scaled))
        }
        Numbers::Round => Err(dump::round4(n)),
        Numbers::Keep if whole && scaled.round() / 10000.0 == n => Ok(scaled.round() as i64),
        Numbers::Keep => Err(n),
    }
}

/// A column of numbers, each written as its difference to the last.
#[derive(Default)]
struct NumberColumn {
    out: Vec<u8>,
    last: i64,
}

impl NumberColumn {
    fn put(&mut self, n: f64, numbers: Numbers) {
        match ten_thousandths(n, numbers) {
            Ok(count) => {
                put_uint(&mut self.out, zigzag(count - self.last) + 1);
                self.last = count;
            }
            Err(n) => {
                self.out.push(0);
                self.out.extend_from_slice(&n.to_bits().to_le_bytes());
            }
        }
    }
}

// ------------------------------------------------------------------- items

/// Hashes an item by folding its bytes in (an item is a handful of small
/// enums).
#[derive(Default)]
struct ItemHasher(u64);

impl Hasher for ItemHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_isize(&mut self, n: isize) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// The items a block names, each once; everywhere else is its number.
#[derive(Default)]
struct ItemTable {
    items: Vec<Item>,
    numbers: HashMap<Item, u64, BuildHasherDefault<ItemHasher>>,
    last: Option<(Item, u64)>,
}

impl ItemTable {
    /// 0 for no item, else 1 + its place in the table.
    fn number(&mut self, item: Option<&Item>) -> u64 {
        let Some(item) = item else { return 0 };
        if let Some((last, n)) = &self.last
            && last == item
        {
            return *n;
        }
        let n = *self.numbers.entry(*item).or_insert_with(|| {
            self.items.push(*item);
            self.items.len() as u64
        });
        self.last = Some((*item, n));
        n
    }

    /// Each item as a letter for its type and a line of text.
    fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Shape(shape) => {
                    out.push(b's');
                    out.extend_from_slice(shape.to_short_key().as_bytes());
                }
                Item::Color(color) => {
                    out.push(b'c');
                    out.extend_from_slice(color.name().as_bytes());
                }
                Item::Boolean(on) => out.extend_from_slice(if *on { b"b1" } else { b"b0" }),
            }
            out.push(b'\n');
        }
        out
    }

    fn read(bytes: &[u8]) -> Result<Vec<Item>> {
        let text = std::str::from_utf8(bytes).map_err(|_| BAD)?;
        text.lines()
            .map(|line| {
                let name = line.get(1..).ok_or(BAD)?;
                match line.as_bytes()[0] {
                    b's' => Shape::parse(name).map(Item::Shape).map_err(|_| BAD),
                    b'c' => Color::from_name(name).map(Item::Color).ok_or(BAD),
                    b'b' => Ok(Item::Boolean(name == "1")),
                    _ => Err(BAD),
                }
            })
            .collect()
    }
}

// ----------------------------------------------------------------- columns

/// The columns one after the other, behind their lengths.
fn join(columns: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(columns.iter().map(|c| c.len() + 4).sum());
    for c in columns {
        put_uint(&mut out, c.len() as u64);
    }
    for c in columns {
        out.extend_from_slice(c);
    }
    out
}

/// The rest of a column.
#[derive(Default, Clone, Copy)]
struct Column<'a> {
    bytes: &'a [u8],
    /// The last number read (for differences).
    last: i64,
}

impl<'a> Column<'a> {
    fn uint(&mut self) -> Result<u64> {
        // Nearly every number is one byte.
        if let Some((&b, rest)) = self.bytes.split_first()
            && b < 0x80
        {
            self.bytes = rest;
            return Ok(u64::from(b));
        }
        let mut n = 0u64;
        for (i, &b) in self.bytes.iter().enumerate().take(10) {
            n |= u64::from(b & 0x7f) << (7 * i);
            if b < 0x80 {
                self.bytes = &self.bytes[i + 1..];
                return Ok(n);
            }
        }
        Err(CUT)
    }

    fn count(&mut self) -> Result<usize> {
        match self.uint()? {
            n if n <= MAX_COUNT => Ok(n as usize),
            _ => Err(BAD),
        }
    }

    /// The next of a column of differences.
    fn step(&mut self) -> Result<i64> {
        self.last = self.last.wrapping_add(unzigzag(self.uint()?));
        Ok(self.last)
    }

    fn coordinate(&mut self) -> Result<i32> {
        i32::try_from(self.step()?).map_err(|_| BAD)
    }

    /// A [`NumberColumn`]'s next number.
    fn number(&mut self) -> Result<f64> {
        match self.uint()? {
            0 => {
                let (raw, rest) = self.bytes.split_at_checked(8).ok_or(CUT)?;
                self.bytes = rest;
                Ok(f64::from_bits(u64::from_le_bytes(
                    raw.try_into().expect("8 bytes"),
                )))
            }
            n => {
                self.last = self.last.wrapping_add(unzigzag(n - 1));
                Ok(self.last as f64 / 10000.0)
            }
        }
    }

    fn item(&mut self, items: &[Item]) -> Result<Option<Item>> {
        match self.uint()? {
            0 => Ok(None),
            n => items.get(n as usize - 1).copied().map(Some).ok_or(BAD),
        }
    }

    fn some_item(&mut self, items: &[Item]) -> Result<Item> {
        self.item(items)?.ok_or(BAD)
    }
}

/// Splits [`join`]ed columns.
fn split<const N: usize>(bytes: &[u8]) -> Result<[Column<'_>; N]> {
    let mut all = Column { bytes, last: 0 };
    let mut lengths = [0usize; N];
    for n in &mut lengths {
        *n = all.uint()? as usize;
    }
    let mut rest = all.bytes;
    let mut columns = [Column::default(); N];
    for (column, n) in columns.iter_mut().zip(lengths) {
        (column.bytes, rest) = rest.split_at_checked(n).ok_or(CUT)?;
    }
    if rest.is_empty() {
        Ok(columns)
    } else {
        Err(BAD)
    }
}

// --------------------------------------------------------------- buildings

const MINER: u64 = 1;
const PROCESSOR: u64 = 1 << 1;
const EJECTOR: u64 = 1 << 2;
const STORAGE: u64 = 1 << 3;
const TUNNEL: u64 = 1 << 4;
const PINS: u64 = 1 << 5;
const SIGNAL: u64 = 1 << 6;
const LEVER: u64 = 1 << 7;
const READER: u64 = 1 << 8;
const FILTER: u64 = 1 << 9;

/// The components a save has data of for this building
/// (`dump::component_order`).
fn saved_components(e: BuildingRef<'_>) -> u64 {
    let bit = |on: bool, bit: u64| if on { bit } else { 0 };
    let all = bit(e.miner.is_some(), MINER)
        | bit(e.item_processor.is_some(), PROCESSOR)
        | bit(e.item_ejector.is_some(), EJECTOR)
        | bit(e.storage.is_some(), STORAGE)
        | bit(e.underground_belt.is_some(), TUNNEL)
        | bit(e.wired_pins().is_some(), PINS)
        | bit(e.constant_signal().is_some(), SIGNAL)
        | bit(e.lever().is_some(), LEVER)
        | bit(e.belt_reader().is_some(), READER)
        | bit(e.filter().is_some(), FILTER);
    all & if all & READER != 0 {
        PINS | EJECTOR | PROCESSOR | READER
    } else if all & FILTER != 0 {
        PINS | EJECTOR | FILTER
    } else if all & SIGNAL != 0 {
        EJECTOR | PINS | SIGNAL
    } else if all & LEVER != 0 {
        PINS | LEVER
    } else {
        MINER | PROCESSOR | EJECTOR | STORAGE | TUNNEL | PINS
    }
}

/// What the buildings of a kind have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kind {
    code: u32,
    /// `rotation` and `originalRotation` in quarter turns, as `4 a + b`.
    rotations: u8,
    components: u64,
    ejector_slots: usize,
    pins: usize,
}

fn from_quarter_turns(n: u8) -> Rotation {
    Rotation::from_degrees(i32::from(n & 3) * 90).expect("a quarter turn")
}

impl Kind {
    fn of(e: BuildingRef<'_>) -> Kind {
        let components = saved_components(e);
        Kind {
            code: e.static_map.code.0,
            rotations: e.static_map.rotation.quarter_turns() * 4
                + e.static_map.original_rotation.quarter_turns(),
            components,
            ejector_slots: match &e.item_ejector {
                Some(ejector) if components & EJECTOR != 0 => ejector.slots.len(),
                _ => 0,
            },
            pins: match e.wired_pins() {
                Some(pins) if components & PINS != 0 => pins.slots.len(),
                _ => 0,
            },
        }
    }

    /// A building of this kind as `from_dump` makes it before it reads the
    /// saved data, if this game has such buildings.
    fn prototype(&self) -> Result<Building> {
        let data = try_building_data(BuildingCode(self.code)).ok_or("an unknown building")?;
        let entity = data.meta.create_entity(
            TileVec::new(0, 0),
            from_quarter_turns(self.rotations >> 2),
            from_quarter_turns(self.rotations),
            data.rotation_variant,
            data.variant,
        );
        let mut kind = Kind::of(entity.as_parts());
        if kind.components & SIGNAL != 0 && self.components & EJECTOR == 0 {
            // Older files have constant producers without their ejector.
            kind.components &= !EJECTOR;
            kind.ejector_slots = 0;
        }
        if kind == *self { Ok(entity) } else { Err(BAD) }
    }
}

/// The columns of a block of buildings.
#[derive(Default)]
struct EntityColumns {
    items: ItemTable,
    kinds: Vec<Kind>,
    /// The first kind with a code and rotations, plus one, by both.
    kind_index: Vec<u32>,
    kind: Vec<u8>,
    uid: Vec<u8>,
    x: Vec<u8>,
    y: Vec<u8>,
    last: (u64, i32, i32),
    mining_time: NumberColumn,
    /// Counts, `nextOutputSlot`, and whether a lever is on.
    count: Vec<u8>,
    ejector_item: Vec<u8>,
    ejector_progress: NumberColumn,
    pin_value: Vec<u8>,
    /// Every other item.
    item: Vec<u8>,
    tunnel_time: NumberColumn,
    filter_progress: NumberColumn,
}

impl EntityColumns {
    /// Room for what most blocks need, so that the columns rarely grow.
    fn with_room() -> EntityColumns {
        let room = |bytes: usize| Vec::with_capacity(BLOCK_ENTITIES * bytes);
        EntityColumns {
            kind: room(1),
            uid: room(1),
            x: room(1),
            y: room(1),
            ..EntityColumns::default()
        }
    }

    fn kind_number(&mut self, e: BuildingRef<'_>) -> usize {
        let kind = Kind::of(e);
        let at = kind.code as usize * 16 + usize::from(kind.rotations);
        if at >= self.kind_index.len() {
            self.kind_index.resize(at + 1, 0);
        }
        if let Some(first) = self.kind_index[at].checked_sub(1)
            && self.kinds[first as usize] == kind
        {
            return first as usize;
        }
        // New, or one of several for its code (which no building is).
        let n = self
            .kinds
            .iter()
            .position(|k| *k == kind)
            .unwrap_or_else(|| {
                self.kinds.push(kind);
                self.kinds.len() - 1
            });
        self.kind_index[at] = n as u32 + 1;
        n
    }

    fn put(&mut self, e: BuildingRef<'_>, numbers: Numbers) {
        let kind = self.kind_number(e);
        put_uint(&mut self.kind, kind as u64);
        let components = self.kinds[kind].components;
        let origin = e.static_map.origin;
        let (uid, x, y) = self.last;
        // Ascending, so the difference is at least 1 (after the first).
        put_uint(&mut self.uid, e.uid.0 - uid);
        put_uint(&mut self.x, zigzag(i64::from(origin.x) - i64::from(x)));
        put_uint(&mut self.y, zigzag(i64::from(origin.y) - i64::from(y)));
        self.last = (e.uid.0, origin.x, origin.y);
        let has = |bit: u64| components & bit != 0;
        if has(MINER)
            && let Some(miner) = &e.miner
        {
            self.mining_time.put(miner.last_mining_time, numbers);
            put_uint(&mut self.count, miner.item_chain_buffer.len() as u64);
            for item in &miner.item_chain_buffer {
                put_uint(&mut self.item, self.items.number(Some(item)));
            }
        }
        if has(PROCESSOR)
            && let Some(processor) = &e.item_processor
        {
            put_uint(&mut self.count, processor.next_output_slot);
        }
        if has(EJECTOR)
            && let Some(ejector) = &e.item_ejector
        {
            for slot in &ejector.slots {
                put_uint(
                    &mut self.ejector_item,
                    self.items.number(slot.item.as_ref()),
                );
                self.ejector_progress.put(slot.progress, numbers);
            }
        }
        if has(STORAGE)
            && let Some(storage) = &e.storage
        {
            put_uint(&mut self.count, storage.stored_count);
            put_uint(
                &mut self.item,
                self.items.number(storage.stored_item.as_ref()),
            );
        }
        if has(TUNNEL)
            && let Some(tunnel) = &e.underground_belt
        {
            put_uint(&mut self.count, tunnel.pending_items.len() as u64);
            for (item, time) in &tunnel.pending_items {
                put_uint(&mut self.item, self.items.number(Some(item)));
                self.tunnel_time.put(*time, numbers);
            }
        }
        if has(PINS)
            && let Some(pins) = e.wired_pins()
        {
            for slot in &pins.slots {
                put_uint(&mut self.pin_value, self.items.number(slot.value.as_ref()));
            }
        }
        if has(SIGNAL)
            && let Some(signal) = e.constant_signal()
        {
            put_uint(&mut self.item, self.items.number(signal.as_ref()));
        }
        if has(LEVER)
            && let Some(on) = e.lever()
        {
            put_uint(&mut self.count, u64::from(on));
        }
        if has(READER)
            && let Some(reader) = e.belt_reader()
        {
            put_uint(&mut self.item, self.items.number(reader.last_item.as_ref()));
        }
        if has(FILTER)
            && let Some(filter) = e.filter()
        {
            for list in [
                &filter.pending_items_to_leave_through,
                &filter.pending_items_to_reject,
            ] {
                put_uint(&mut self.count, list.len() as u64);
                for p in list {
                    put_uint(&mut self.item, self.items.number(Some(&p.item)));
                    self.filter_progress.put(p.progress, numbers);
                }
            }
        }
    }

    fn finish(self) -> Vec<u8> {
        let mut kinds = Vec::new();
        for k in &self.kinds {
            put_uint(&mut kinds, u64::from(k.code));
            put_uint(&mut kinds, u64::from(k.rotations));
            put_uint(&mut kinds, k.components);
            put_uint(&mut kinds, k.ejector_slots as u64);
            put_uint(&mut kinds, k.pins as u64);
        }
        join(&[
            &self.items.write(),
            &kinds,
            &self.kind,
            &self.uid,
            &self.x,
            &self.y,
            &self.mining_time.out,
            &self.count,
            &self.ejector_item,
            &self.ejector_progress.out,
            &self.pin_value,
            &self.item,
            &self.tunnel_time.out,
            &self.filter_progress.out,
        ])
    }
}

/// How many columns [`EntityColumns`] writes.
const ENTITY_COLUMNS: usize = 14;

/// Whether `from_dump` takes the number (`types.float`, `types.ufloat`).
fn float_ok(n: f64) -> bool {
    n.is_finite()
}

fn ufloat_ok(n: f64) -> bool {
    n.is_finite() && n >= 0.0
}

/// The kinds a block names: the components each has data of, and a building
/// of it.
fn read_kinds(mut kinds: Column<'_>) -> Result<Vec<(u64, Building)>> {
    let mut prototypes = Vec::new();
    while !kinds.bytes.is_empty() {
        let kind = Kind {
            code: u32::try_from(kinds.uint()?).map_err(|_| BAD)?,
            rotations: kinds.uint()? as u8 & 15,
            components: kinds.uint()?,
            ejector_slots: kinds.count()?,
            pins: kinds.count()?,
        };
        prototypes.push((kind.components, kind.prototype()?));
    }
    Ok(prototypes)
}

/// What a loader makes room for before it reads the buildings.
#[derive(Default)]
struct Room {
    /// The tiles each building stands on.
    areas: Vec<TileRect>,
    /// How many have an ejector, a processor, a storage, a tunnel and a
    /// miner.
    parts: [usize; 5],
}

impl Room {
    /// Adds a block's buildings, read without the rest of them; `false`
    /// where one is farther out than a loader takes.
    fn add(&mut self, block: &Block) -> Result<bool> {
        let [_, kinds, mut kind, _, mut x, mut y, ..] = split::<ENTITY_COLUMNS>(&block.bytes)?;
        let kinds: Vec<_> = read_kinds(kinds)?
            .iter()
            .map(|(_, b)| {
                let parts = [
                    b.item_ejector.is_some(),
                    b.item_processor.is_some(),
                    b.storage.is_some(),
                    b.underground_belt.is_some(),
                    b.miner.is_some(),
                ];
                (b.static_map.tile_space_bounds(), parts.map(usize::from))
            })
            .collect();
        if block.count as usize > kind.bytes.len() {
            return Err(CUT);
        }
        let far = |n: i32| n.unsigned_abs() > MAX_COORDINATE.unsigned_abs();
        for _ in 0..block.count {
            let (area, parts) = kinds.get(kind.uint()? as usize).ok_or(BAD)?;
            let (x, y) = (x.coordinate()?, y.coordinate()?);
            if far(x) || far(y) {
                return Ok(false);
            }
            self.areas
                .push(TileRect::new(area.x + x, area.y + y, area.w, area.h));
            for (all, n) in self.parts.iter_mut().zip(parts) {
                *all += n;
            }
        }
        Ok(true)
    }
}

/// A block's buildings as `from_dump` makes them from the same save, and
/// whether it would take each of their numbers.
fn read_entities(block: &Block) -> Result<(Vec<Building>, bool)> {
    let [
        items,
        kinds,
        mut kind,
        mut uid,
        mut x,
        mut y,
        mut mining_time,
        mut count,
        mut ejector_item,
        mut ejector_progress,
        mut pin_value,
        mut item,
        mut tunnel_time,
        mut filter_progress,
    ] = split::<ENTITY_COLUMNS>(&block.bytes)?;
    let items = ItemTable::read(items.bytes)?;
    let prototypes = read_kinds(kinds)?;
    // Every building has a byte or more in the kind column.
    if block.count as usize > kind.bytes.len() {
        return Err(CUT);
    }
    let mut sound = true;
    let mut last_uid = 0u64;
    let mut out = Vec::with_capacity(block.count as usize);
    for _ in 0..block.count {
        let (components, prototype) = prototypes.get(kind.uint()? as usize).ok_or(BAD)?;
        let mut e = prototype.clone();
        last_uid = last_uid.checked_add(uid.uint()?).ok_or(BAD)?;
        e.uid = EntityId(last_uid);
        e.static_map.origin = TileVec::new(x.coordinate()?, y.coordinate()?);
        let has = |bit: u64| components & bit != 0;
        if has(MINER)
            && let Some(miner) = &mut e.miner
        {
            miner.last_mining_time = mining_time.number()?;
            sound &= ufloat_ok(miner.last_mining_time);
            for _ in 0..count.count()? {
                miner.item_chain_buffer.push(item.some_item(&items)?);
            }
        }
        if has(PROCESSOR)
            && let Some(processor) = &mut e.item_processor
        {
            processor.next_output_slot = count.uint()?;
            sound &= processor.next_output_slot as f64 <= MAX_SAFE_INTEGER;
        }
        if has(EJECTOR)
            && let Some(ejector) = &mut e.item_ejector
        {
            for slot in &mut ejector.slots {
                slot.item = ejector_item.item(&items)?;
                slot.progress = ejector_progress.number()?;
                sound &= float_ok(slot.progress);
            }
        }
        if has(STORAGE)
            && let Some(storage) = &mut e.storage
        {
            storage.stored_count = count.uint()?;
            storage.stored_item = item.item(&items)?;
            sound &= storage.stored_count as f64 <= MAX_SAFE_INTEGER;
        }
        if has(TUNNEL)
            && let Some(tunnel) = &mut e.underground_belt
        {
            for _ in 0..count.count()? {
                let time = tunnel_time.number()?;
                sound &= float_ok(time);
                tunnel.pending_items.push((item.some_item(&items)?, time));
            }
        }
        if has(PINS)
            && let Some(pins) = e.wired_pins_mut()
        {
            for slot in &mut pins.slots {
                slot.value = pin_value.item(&items)?;
            }
        }
        if has(SIGNAL) {
            e.set_constant_signal(Some(item.item(&items)?));
        }
        if has(LEVER) {
            e.set_lever(Some(count.uint()? != 0));
        }
        if has(READER)
            && let Some(reader) = e.belt_reader_mut()
        {
            reader.last_item = item.item(&items)?;
        }
        if has(FILTER)
            && let Some(filter) = e.filter_mut()
        {
            for list in [
                &mut filter.pending_items_to_leave_through,
                &mut filter.pending_items_to_reject,
            ] {
                for _ in 0..count.count()? {
                    let progress = filter_progress.number()?;
                    sound &= ufloat_ok(progress);
                    list.push(PendingFilterItem {
                        item: item.some_item(&items)?,
                        progress,
                    });
                }
            }
        }
        out.push(e);
    }
    Ok((out, sound))
}

// -------------------------------------------------------------- belt paths

/// The columns of a block of belt paths. Belts placed in a row have ids in a
/// row, and a full belt's items are alike and equally far apart, so those
/// three lists hold runs: how many, and of what.
#[derive(Default)]
struct PathColumns {
    items: ItemTable,
    /// How many belts, then how many items, of each path.
    count: Vec<u8>,
    /// Runs of equal differences between a path's belts' ids.
    belt: Vec<u8>,
    last_uid: i64,
    item: Vec<u8>,
    distance: Vec<u8>,
    spacing: NumberColumn,
}

/// `list` as runs of equal values.
fn runs<T: Copy + PartialEq>(
    list: impl Iterator<Item = T>,
    mut put: impl FnMut(&mut Vec<u8>, T),
    out: &mut Vec<u8>,
) {
    let mut run: Option<(T, u64)> = None;
    for value in list {
        match &mut run {
            Some((of, n)) if *of == value => *n += 1,
            _ => {
                if let Some((of, n)) = run {
                    put_uint(out, n);
                    put(out, of);
                }
                run = Some((value, 1));
            }
        }
    }
    if let Some((of, n)) = run {
        put_uint(out, n);
        put(out, of);
    }
}

impl PathColumns {
    fn put(&mut self, path: &BeltPath, numbers: Numbers) {
        put_uint(&mut self.count, path.entity_path.len() as u64);
        put_uint(&mut self.count, path.items.len() as u64);
        let mut last = self.last_uid;
        runs(
            path.entity_path.iter().map(|e| {
                let step = (e.0 as i64).wrapping_sub(last);
                last = e.0 as i64;
                step
            }),
            |out, step| put_uint(out, zigzag(step)),
            &mut self.belt,
        );
        self.last_uid = last;
        let items = &mut self.items;
        runs(
            path.items.iter().map(|(_, item)| items.number(Some(item))),
            put_uint,
            &mut self.item,
        );
        runs(
            path.items
                .iter()
                .map(|(distance, _)| ten_thousandths(*distance, numbers).map_err(f64::to_bits)),
            |out, distance| match distance {
                Ok(count) => put_uint(out, zigzag(count) + 1),
                Err(bits) => {
                    out.push(0);
                    out.extend_from_slice(&bits.to_le_bytes());
                }
            },
            &mut self.distance,
        );
        self.spacing.put(path.spacing_to_first_item, numbers);
    }

    fn finish(self) -> Vec<u8> {
        join(&[
            &self.items.write(),
            &self.count,
            &self.belt,
            &self.item,
            &self.distance,
            &self.spacing.out,
        ])
    }
}

/// A saved belt path.
#[derive(Debug)]
struct SavedPath {
    belts: Vec<EntityId>,
    items: Vec<(f64, Item)>,
    spacing: f64,
}

/// A block's belt paths, and whether `from_dump` would take each of their
/// numbers.
fn read_paths(block: &Block) -> Result<(Vec<SavedPath>, bool)> {
    let [
        items,
        mut count,
        mut belt,
        mut item,
        mut distance,
        mut spacing,
    ] = split::<6>(&block.bytes)?;
    let items = ItemTable::read(items.bytes)?;
    if block.count as usize > count.bytes.len() {
        return Err(CUT);
    }
    let mut sound = true;
    let mut last_uid = 0i64;
    let mut held = 0;
    let mut out = Vec::with_capacity(block.count as usize);
    for _ in 0..block.count {
        let (belts, on_it) = (count.count()?, count.count()?);
        held += belts + on_it;
        if held as u64 > MAX_COUNT {
            return Err(BAD);
        }
        let mut path = SavedPath {
            belts: Vec::with_capacity(belts),
            items: Vec::with_capacity(on_it),
            spacing: 0.0,
        };
        let run = |column: &mut Column<'_>, left: usize| match column.count()? {
            n if (1..=left).contains(&n) => Ok(n),
            _ => Err(BAD),
        };
        while path.belts.len() < belts {
            let n = run(&mut belt, belts - path.belts.len())?;
            let step = unzigzag(belt.uint()?);
            for _ in 0..n {
                last_uid = last_uid.wrapping_add(step);
                path.belts
                    .push(EntityId(u64::try_from(last_uid).map_err(|_| BAD)?));
            }
        }
        while path.items.len() < on_it {
            let n = run(&mut item, on_it - path.items.len())?;
            let of = item.some_item(&items)?;
            path.items.extend(std::iter::repeat_n((0.0, of), n));
        }
        let mut at = 0;
        while at < on_it {
            let n = run(&mut distance, on_it - at)?;
            // Each run's distance stands by itself.
            distance.last = 0;
            let d = distance.number()?;
            sound &= ufloat_ok(d);
            for (of, _) in &mut path.items[at..at + n] {
                *of = d;
            }
            at += n;
        }
        path.spacing = spacing.number()?;
        sound &= ufloat_ok(path.spacing) && belts > 0;
        out.push(path);
    }
    Ok((out, sound))
}

// ---------------------------------------------------------------- the world

impl World {
    /// What a save keeps of the game as it is now. This is the part of
    /// saving that has to hold the game still.
    pub fn snapshot(&self, extras: &SaveExtras) -> Snapshot {
        self.snapshot_with(self.to_dump_without_lists(extras), Numbers::Round)
    }

    fn snapshot_with(&self, head: Value, numbers: Numbers) -> Snapshot {
        let slots = self.entities.slot_count();
        let entity_blocks = slots.div_ceil(BLOCK_ENTITIES);
        // Where each block of paths starts.
        let ids = self.belts.path_ids();
        let mut starts = vec![0];
        let (mut parts, mut all_parts) = (0, 0);
        for (i, id) in ids.iter().enumerate() {
            if parts >= BLOCK_PATH_PARTS {
                starts.push(i);
                parts = 0;
            }
            let path = self.belts.get(*id);
            let n = 1 + path.entity_path.len() + path.items.len();
            parts += n;
            all_parts += n;
        }
        starts.push(ids.len());
        // The buildings' blocks and the paths' in one go, so the threads
        // are started once.
        let mut blocks = in_parallel(entity_blocks + starts.len() - 1, slots + all_parts, |i| {
            if i < entity_blocks {
                let mut columns = EntityColumns::with_room();
                let mut count = 0;
                for e in self
                    .entities
                    .buildings_in(i * BLOCK_ENTITIES..slots.min((i + 1) * BLOCK_ENTITIES))
                {
                    columns.put(e, numbers);
                    count += 1;
                }
                Block {
                    count,
                    bytes: columns.finish(),
                }
            } else {
                let i = i - entity_blocks;
                let mut columns = PathColumns::default();
                let ids = &ids[starts[i]..starts[i + 1]];
                for id in ids {
                    columns.put(self.belts.get(*id), numbers);
                }
                Block {
                    count: ids.len() as u32,
                    bytes: columns.finish(),
                }
            }
        });
        let belt_paths = blocks.split_off(entity_blocks);
        let entities = blocks;
        let some = |blocks: Vec<Block>| blocks.into_iter().filter(|b| b.count > 0).collect();
        Snapshot {
            head,
            entities: some(entities),
            belt_paths: some(belt_paths),
        }
    }

    /// [`World::from_dump`] of the dump a snapshot was made of, without
    /// making the dump. `None` where that would refuse it: load
    /// [`Snapshot::to_dump`] instead, which says why.
    pub fn from_snapshot(snapshot: &Snapshot, tick_rate: f64) -> Option<(World, SaveExtras)> {
        let mut loader = dump::Loader::start(&snapshot.head, tick_rate).ok()?;
        let count = |blocks: &[Block]| blocks.iter().map(|b| b.count as usize).sum::<usize>();
        let buildings = count(&snapshot.entities);
        let next_uid = loader.next_uid;
        let world = &mut loader.world;
        let mut room = Room::default();
        for block in &snapshot.entities {
            if !room.add(block).ok()? {
                return None;
            }
        }
        world.entities.reserve(buildings, room.parts);
        world.map.create_chunks(&room.areas);
        let mut areas = room.areas.into_iter();
        let mut last_uid = None;
        // A few blocks at a time, so that the buildings are never all in
        // memory twice.
        for blocks in snapshot.entities.chunks(BLOCKS_AT_ONCE) {
            for block in in_parallel(blocks.len(), buildings, |i| read_entities(&blocks[i]).ok()) {
                let (entities, sound) = block?;
                if !sound {
                    return None;
                }
                for (e, area) in entities.into_iter().zip(&mut areas) {
                    let uid = e.uid;
                    if last_uid >= Some(uid)
                        || uid.0 >= next_uid
                        || !world.map.try_place_static_entity(uid, area, e.layer)
                    {
                        return None;
                    }
                    last_uid = Some(uid);
                    world.entities.register(e, uid);
                }
            }
        }

        let blocks = in_parallel(snapshot.belt_paths.len(), buildings, |i| {
            read_paths(&snapshot.belt_paths[i]).ok()
        });
        let mut belts = 0;
        let mut any = false;
        for block in blocks {
            let (paths, sound) = block?;
            if !sound {
                return None;
            }
            for path in paths {
                let mut length = 0.0;
                // Where the next belt has to be, and which way it runs.
                let mut follow_up: Option<(TileVec, Direction)> = None;
                for &id in &path.belts {
                    let e = world.entities.get(id)?;
                    let belt = e.belt.as_ref()?;
                    // In two paths, or twice in this one: only the belt
                    // behind one leads to it, so a path that comes back to
                    // any of its belts comes back to its first.
                    if belt.assigned_path.is_some() || (follow_up.is_some() && id == path.belts[0])
                    {
                        return None;
                    }
                    let runs = e.static_map.local_direction_to_world(Direction::Top);
                    if follow_up.is_some_and(|next| next != (e.static_map.origin, runs)) {
                        return None;
                    }
                    let out = e.static_map.local_direction_to_world(belt.direction);
                    follow_up = Some((e.static_map.origin + out.to_vector(), out));
                    length += belt.effective_length_tiles();
                }
                let used = path.spacing + path.items.iter().map(|(d, _)| d).sum::<f64>();
                if used > length + 0.01 {
                    return None;
                }
                belts += path.belts.len();
                any = true;
                world.belt_restore_path(path.belts, path.items.into(), path.spacing);
            }
        }
        if !any {
            // "Old savegames might not have paths yet."
            world.recompute_all_belt_paths();
        } else if belts != world.entities.with(crate::entity::Component::Belt).len() {
            // A belt in no path.
            return None;
        }
        loader.finish().ok()
    }
}

/// What reading a snapshot's blocks one by one left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unread {
    /// Buildings in blocks that make no sense.
    pub entities: usize,
    /// Belt paths in such blocks.
    pub belt_paths: usize,
}

impl Snapshot {
    /// The snapshot of a loaded dump: `world` is what [`World::from_dump`]
    /// made of it. Reading it back gives that world again, to the last
    /// digit.
    pub fn of_loaded_dump(dump: &Value, world: &World) -> Snapshot {
        let mut head = super::value::Object::new();
        for (k, v) in dump.as_object().into_iter().flat_map(|o| o.iter()) {
            let v = match k {
                "entities" | "beltPaths" => Value::Array(Vec::new()),
                _ => v.clone(),
            };
            head.insert(k.to_owned(), v);
        }
        world.snapshot_with(head.into(), Numbers::Keep)
    }

    /// How many buildings it holds.
    pub fn building_count(&self) -> usize {
        self.entities.iter().map(|b| b.count as usize).sum()
    }

    /// The dump it was made of ([`World::to_dump`]), as far as its blocks
    /// can be read.
    pub fn to_dump(&self) -> (Value, Unread) {
        let mut unread = Unread::default();
        let mut entities = Vec::with_capacity(self.building_count());
        for block in &self.entities {
            match read_entities(block) {
                Ok((all, _)) => {
                    entities.extend(all.iter().map(|b| dump::saved_entity_value(b.as_parts())))
                }
                Err(_) => unread.entities += block.count as usize,
            }
        }
        let mut paths = Vec::new();
        for block in &self.belt_paths {
            match read_paths(block) {
                Ok((all, _)) => paths.extend(
                    all.iter()
                        .map(|p| dump::saved_belt_path_value(&p.belts, &p.items, p.spacing)),
                ),
                Err(_) => unread.belt_paths += block.count as usize,
            }
        }
        let mut head = self.head.clone();
        if let Value::Object(o) = &mut head {
            for (key, list) in [("entities", entities), ("beltPaths", paths)] {
                match o.get_mut(key) {
                    Some(v) => *v = Value::Array(list),
                    None => o.insert(key, Value::Array(list)),
                }
            }
        }
        (head, unread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_kept_as_the_dump_rounds_it() {
        let mut n = 0.000_012_3f64;
        let mut all = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.63,
            0.78,
            0.0003,
            1.0001,
            -0.5,
            1e-9,
            -1e-9,
            9e11,
            9e15,
            -9e15,
            1e300,
            f64::NAN,
            f64::INFINITY,
        ];
        while n < 1e12 {
            all.extend([n, -n, dump::round4(n)]);
            n *= 1.000_37;
        }
        for n in all {
            for (numbers, want) in [(Numbers::Round, dump::round4(n)), (Numbers::Keep, n)] {
                let mut column = NumberColumn::default();
                column.put(1234.5, numbers);
                column.put(n, numbers);
                let mut read = Column {
                    bytes: &column.out,
                    last: 0,
                };
                read.number().unwrap();
                let got = read.number().unwrap();
                assert!(
                    got == want || got.is_nan() && want.is_nan(),
                    "{n}: {got}, not {want}"
                );
            }
        }
    }
}
