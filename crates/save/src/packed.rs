//! shapez.rs's savegame file: `savegame-{id}.shapez`, the game's
//! [`Snapshot`] with each block compressed on its own.
//!
//! ```text
//! shapez.rs savegame 2\n
//! section*
//! ```
//!
//! A section is `SAV`, a letter for what it holds, how much (`u32`: the
//! block's buildings or belt paths), its length unpacked and packed (`u32`
//! each), a CRC-32 of all that and of the packed bytes, and the packed bytes
//! (raw DEFLATE). Numbers are little-endian. The letters:
//!
//! - `H`, the head: JSON of `version`, `lastUpdate`, `mods`, how many
//!   `entities` and `beltPaths` there are, and `dump`: the savegame dump
//!   with those two lists empty. It is the first section and, again, the
//!   last, so that no single bad spot takes it.
//! - `E`, a block of buildings, and `P`, one of belt paths, in order
//!   (`shapez_sim::save::compact`).
//!
//! Damage is always noticed and costs the sections it is in: reading goes on
//! at the next section that checks out. Files from before (`text`, readable
//! JSON) still open, and `shapez --text FILE` writes any savegame that way.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use shapez_sim::save::compact::{Block, Snapshot};
use shapez_sim::save::{Object, SAVEGAME_VERSION, Value, json};

use crate::file::{FileError, SavegameData};
use crate::gzip::{MAX_DECOMPRESSED, crc32};
use crate::text;

/// How the file starts, before its container version.
const MAGIC: &[u8] = b"shapez.rs savegame ";
/// The container version this writes, and the newest it reads.
const CONTAINER: u32 = 2;
/// How each section starts.
const MARK: &[u8] = b"SAV";
/// The bytes of a section before its data.
const SECTION_HEAD: usize = 20;
/// DEFLATE effort, 0-10. Beyond this, files get no smaller to speak of.
const LEVEL: u8 = 7;

/// Whether `file` is one of these (with a bad spot in its first line, by
/// the section after it).
pub fn is_packed(file: &[u8]) -> bool {
    file.starts_with(MAGIC) || file.get(MAGIC.len() + 2..MAGIC.len() + 6) == Some(b"SAVH")
}

fn checksum(head: &[u8], data: &[u8]) -> u32 {
    // (Of the two one after the other; the head is short.)
    let mut all = Vec::with_capacity(head.len() + data.len());
    all.extend_from_slice(head);
    all.extend_from_slice(data);
    crc32(&all)
}

/// Makes a file a section at a time, so that a page, which has no threads,
/// can spread the work over several frames.
pub struct Packer {
    snapshot: Snapshot,
    head: Vec<u8>,
    /// The next block: the buildings', then the belt paths'.
    next: usize,
    out: Vec<u8>,
}

impl Packer {
    pub fn new(snapshot: Snapshot, last_update: f64, mods: Vec<Value>) -> Packer {
        let count = |blocks: &[Block]| -> u64 { blocks.iter().map(|b| u64::from(b.count)).sum() };
        let head: Value = Object::new()
            .with("version", u64::from(SAVEGAME_VERSION).into())
            .with("lastUpdate", last_update.into())
            .with("mods", Value::Array(mods))
            .with("entities", count(&snapshot.entities).into())
            .with("beltPaths", count(&snapshot.belt_paths).into())
            .with("dump", snapshot.head.clone())
            .into();
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(format!("{CONTAINER}\n").as_bytes());
        let mut packer = Packer {
            snapshot,
            head: json::stringify(&head).into_bytes(),
            next: 0,
            out,
        };
        packer.put_head();
        packer
    }

    fn put_head(&mut self) {
        section(&mut self.out, b'H', 1, &self.head);
    }

    /// Packs the next block; whether there are more.
    pub fn step(&mut self) -> bool {
        let Snapshot {
            entities,
            belt_paths,
            ..
        } = &mut self.snapshot;
        let first_path = entities.len();
        let (letter, block) = match self.next.checked_sub(first_path) {
            None => (b'E', &mut entities[self.next]),
            Some(i) if i < belt_paths.len() => (b'P', &mut belt_paths[i]),
            Some(_) => return false,
        };
        // Its memory goes as soon as it is packed.
        let bytes = std::mem::take(&mut block.bytes);
        section(&mut self.out, letter, block.count, &bytes);
        self.next += 1;
        self.next < first_path + self.snapshot.belt_paths.len()
    }

    /// The whole file.
    pub fn finish(mut self) -> Vec<u8> {
        while self.step() {}
        self.put_head();
        self.out
    }
}

fn section(out: &mut Vec<u8>, letter: u8, count: u32, data: &[u8]) {
    let packed = compress_to_vec(data, LEVEL);
    let start = out.len();
    out.extend_from_slice(MARK);
    out.push(letter);
    for n in [count, data.len() as u32, packed.len() as u32] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    let sum = checksum(&out[start..], &packed);
    out.extend_from_slice(&sum.to_le_bytes());
    out.extend_from_slice(&packed);
}

/// A section read back: its letter, its count, its data still packed, and
/// that data's unpacked length.
struct Section<'a> {
    letter: u8,
    count: u32,
    length: usize,
    packed: &'a [u8],
}

impl<'a> Section<'a> {
    /// The section at the start of `file`, if it is whole.
    fn at(file: &'a [u8]) -> Option<Section<'a>> {
        if !file.starts_with(MARK) {
            return None;
        }
        let (head, rest) = file.split_at_checked(SECTION_HEAD)?;
        let n = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().expect("4 bytes"));
        let packed = rest.get(..n(12) as usize)?;
        (checksum(&head[..16], packed) == n(16)).then_some(Section {
            letter: head[3],
            count: n(4),
            length: n(8) as usize,
            packed,
        })
    }

    fn data(&self) -> Option<Vec<u8>> {
        if self.length > MAX_DECOMPRESSED {
            return None;
        }
        decompress_to_vec_with_limit(self.packed, self.length)
            .ok()
            .filter(|data| data.len() == self.length)
    }
}

/// The file's sections that are whole.
fn sections(file: &[u8]) -> impl Iterator<Item = Section<'_>> {
    let mut rest = file;
    std::iter::from_fn(move || {
        while !rest.is_empty() {
            if let Some(s) = Section::at(rest) {
                rest = &rest[SECTION_HEAD + s.packed.len()..];
                return Some(s);
            }
            // The first line, or damage: on to the next mark.
            rest = &rest[1..];
            let next = rest.windows(MARK.len()).position(|w| w == MARK);
            rest = &rest[next.unwrap_or(rest.len())..];
        }
        None
    })
}

/// A file read back.
#[derive(Debug, Clone, PartialEq)]
pub struct Packed {
    pub last_update: f64,
    pub mods: Vec<Value>,
    /// The game, as far as its sections are whole.
    pub snapshot: Snapshot,
    /// How many buildings and belt paths are missing from it.
    pub missing: (usize, usize),
}

/// Checks the first line's container version.
fn check_container(file: &[u8]) -> Result<(), FileError> {
    if !is_packed(file) {
        return Err(FileError::Invalid("not a shapez.rs savegame".into()));
    }
    let line = file[MAGIC.len()..].split(|&b| b == b'\n').next();
    let version = line
        .and_then(|l| std::str::from_utf8(l).ok())
        .and_then(|l| l.parse::<u32>().ok());
    match version {
        Some(v) if v > CONTAINER => Err(FileError::Newer(u64::from(v))),
        // (A bad digit there doesn't matter: the sections say for
        // themselves whether they are whole.)
        _ => Ok(()),
    }
}

/// The head's object, from the first whole copy of it.
fn read_head(file: &[u8]) -> Result<Object, FileError> {
    let head = sections(file)
        .filter(|s| s.letter == b'H')
        .find_map(|s| String::from_utf8(s.data()?).ok())
        .ok_or_else(|| FileError::Invalid("not a readable savegame".into()))?;
    let Ok(Value::Object(o)) = json::parse(&head) else {
        return Err(FileError::Invalid("not a savegame (not an object)".into()));
    };
    let version = match o.get("version") {
        Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => *n as u64,
        _ => return Err(FileError::Invalid("no version".into())),
    };
    match version.cmp(&u64::from(SAVEGAME_VERSION)) {
        std::cmp::Ordering::Greater => Err(FileError::Newer(version)),
        std::cmp::Ordering::Less => Err(FileError::Older(version)),
        std::cmp::Ordering::Equal => Ok(o),
    }
}

fn number(o: &Object, key: &str) -> f64 {
    o.get(key).and_then(Value::as_number).unwrap_or(0.0)
}

/// When the game was saved and its level (0 without buildings), which the
/// savegame list shows: read from the head alone.
pub fn peek(file: &[u8]) -> Result<(f64, u64), FileError> {
    check_container(file)?;
    let head = read_head(file)?;
    let level = head
        .get("dump")
        .and_then(Value::as_object)
        .and_then(|d| d.get("hubGoals"))
        .and_then(Value::as_object)
        .map_or(0.0, |g| number(g, "level"));
    let empty = number(&head, "entities") == 0.0;
    let level = if empty { 0 } else { level.max(0.0) as u64 };
    Ok((number(&head, "lastUpdate"), level))
}

/// Reads a file, as far as it is whole.
pub fn read(file: &[u8]) -> Result<Packed, FileError> {
    check_container(file)?;
    let mut head = read_head(file)?;
    let dump = match head.get_mut("dump") {
        Some(d @ Value::Object(_)) => std::mem::replace(d, Value::Null),
        _ => return Err(FileError::Invalid("no game data".into())),
    };
    let mut snapshot = Snapshot {
        head: dump,
        entities: Vec::new(),
        belt_paths: Vec::new(),
    };
    for s in sections(file) {
        let blocks = match s.letter {
            b'E' => &mut snapshot.entities,
            b'P' => &mut snapshot.belt_paths,
            _ => continue,
        };
        if let Some(bytes) = s.data() {
            blocks.push(Block {
                count: s.count,
                bytes,
            });
        }
    }
    let missing = |key: &str, blocks: &[Block]| {
        let there: usize = blocks.iter().map(|b| b.count as usize).sum();
        (number(&head, key) as usize).saturating_sub(there)
    };
    Ok(Packed {
        last_update: number(&head, "lastUpdate"),
        missing: (
            missing("entities", &snapshot.entities),
            missing("beltPaths", &snapshot.belt_paths),
        ),
        mods: match head.get("mods") {
            Some(Value::Array(m)) => m.clone(),
            _ => Vec::new(),
        },
        snapshot,
    })
}

impl Packed {
    /// Whether every section was whole.
    pub fn is_whole(&self) -> bool {
        self.missing == (0, 0)
    }

    /// The game as the savegame data every other format gives, and what had
    /// to be left out, in words for the player.
    pub fn into_data(self) -> (SavegameData, Vec<String>) {
        let (mut dump, unread) = self.snapshot.to_dump();
        let mut left_out = Vec::new();
        let buildings = self.missing.0 + unread.entities;
        let paths = self.missing.1 + unread.belt_paths;
        if buildings > 0 {
            left_out.push(text::unreadable(buildings, "entities"));
            drop_paths_without_belts(&mut dump, &mut left_out);
        }
        if paths > 0 {
            left_out.push(text::unreadable(paths, "beltPaths"));
        }
        let data = SavegameData {
            dump: Some(dump),
            last_update: self.last_update,
            mods: self.mods,
        };
        (data, left_out)
    }
}

/// Leaves out the belt paths that lost a belt. The repairing loader would do
/// it too, but it starts over for each one, and a lost block can cut
/// thousands. Their other belts join up again as it loads.
fn drop_paths_without_belts(dump: &mut Value, left_out: &mut Vec<String>) {
    let Some(o) = dump.as_object_mut() else {
        return;
    };
    let uid = |v: &Value| v.as_number().map(f64::to_bits);
    let there: std::collections::HashSet<u64> = o
        .get("entities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| uid(e.as_object()?.get("uid")?))
        .collect();
    let Some(paths) = o.get_mut("beltPaths").and_then(Value::as_array_mut) else {
        return;
    };
    let before = paths.len();
    let mut items = 0;
    paths.retain(|p| {
        let list = |key| {
            p.as_object()
                .and_then(|p| p.get(key))
                .and_then(Value::as_array)
                .unwrap_or(&[])
        };
        let whole = list("entityPath")
            .iter()
            .all(|b| uid(b).is_some_and(|b| there.contains(&b)));
        if !whole {
            items += list("items").len();
        }
        whole
    });
    match (before - paths.len(), items) {
        (0, _) => {}
        (1, items) => left_out.push(format!(
            "a belt line lost some of its belts, and {items} items with them"
        )),
        (n, items) => left_out.push(format!(
            "{n} belt lines lost some of their belts, and {items} items with them"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::save::SaveExtras;
    use shapez_sim::{World, bench};

    fn factory(side: i32) -> World {
        let mut world = World::with_defaults(7);
        for op in &bench::build(side) {
            bench::apply(&mut world, op);
        }
        for _ in 0..50 {
            world.tick();
        }
        world
    }

    fn pack(world: &World) -> Vec<u8> {
        Packer::new(
            world.snapshot(&SaveExtras::default()),
            1_733_500_000_123.0,
            Vec::new(),
        )
        .finish()
    }

    /// Where each section starts.
    fn starts(file: &[u8]) -> Vec<(u8, usize)> {
        sections(file)
            .map(|s| {
                let at = s.packed.as_ptr() as usize - file.as_ptr() as usize;
                (s.letter, at - SECTION_HEAD)
            })
            .collect()
    }

    #[test]
    fn a_game_comes_back_as_it_was() {
        for side in [0, 3, 20] {
            let world = factory(side);
            let file = pack(&world);
            assert!(is_packed(&file));
            let packed = read(&file).unwrap();
            assert!(packed.is_whole());
            assert_eq!(packed.snapshot, world.snapshot(&SaveExtras::default()));
            let (data, left_out) = packed.into_data();
            assert!(left_out.is_empty());
            assert_eq!(data.last_update, 1_733_500_000_123.0);
            assert_eq!(data.dump, Some(world.to_dump(&SaveExtras::default())));
            let level = if side == 0 { 0 } else { world.hub_goals.level };
            assert_eq!(peek(&file).unwrap(), (1_733_500_000_123.0, level));
        }
    }

    #[test]
    fn a_step_at_a_time_makes_the_same_file() {
        let world = factory(20);
        let mut packer = Packer::new(world.snapshot(&SaveExtras::default()), 5.0, Vec::new());
        let mut steps = 1;
        while packer.step() {
            steps += 1;
        }
        assert!(steps > 2, "{steps} steps");
        assert!(!packer.step());
        let whole = Packer::new(world.snapshot(&SaveExtras::default()), 5.0, Vec::new());
        assert!(packer.finish() == whole.finish());
    }

    #[test]
    fn a_bad_first_line_costs_nothing() {
        let file = pack(&factory(3));
        for at in 0..MAGIC.len() + 2 {
            let mut bad = file.clone();
            bad[at] ^= 0x80;
            assert!(is_packed(&bad));
            assert_eq!(read(&bad), read(&file), "byte {at}");
        }
    }

    #[test]
    fn newer_files_say_so() {
        let mut file = pack(&factory(0));
        assert_eq!(file[MAGIC.len()], b'2');
        file[MAGIC.len()] = b'3';
        assert_eq!(read(&file), Err(FileError::Newer(3)));
        assert_eq!(peek(&file), Err(FileError::Newer(3)));
    }

    /// Any one damaged byte is noticed, and costs at most its section.
    #[test]
    fn damage_costs_only_its_section() {
        let world = factory(20);
        let file = pack(&world);
        let whole = read(&file).unwrap();
        let sections = starts(&file);
        assert!(sections.iter().filter(|(l, _)| *l == b'E').count() > 1);
        for (i, &(letter, start)) in sections.iter().enumerate() {
            let end = sections.get(i + 1).map_or(file.len(), |s| s.1);
            for at in [start, start + 3, start + 5, start + 13, start + 17, end - 1] {
                let mut bad = file.clone();
                bad[at] ^= 0x10;
                let read = read(&bad).unwrap();
                if letter == b'H' {
                    assert_eq!(read, whole, "the other copy is used");
                    continue;
                }
                assert!(!read.is_whole());
                let lost = if letter == b'E' {
                    read.missing.0
                } else {
                    read.missing.1
                };
                assert!(lost > 0);
                assert_eq!(
                    read.snapshot.entities.len() + read.snapshot.belt_paths.len() + 1,
                    whole.snapshot.entities.len() + whole.snapshot.belt_paths.len()
                );
                let (data, left_out) = read.into_data();
                assert!(!left_out.is_empty());
                World::from_dump_repairing(&data.dump.unwrap(), 60.0).unwrap();
            }
        }
    }

    /// A file cut off anywhere is noticed.
    #[test]
    fn a_cut_file_is_never_taken_for_a_whole_one() {
        let file = pack(&factory(3));
        let last = starts(&file).last().unwrap().1;
        for end in 0..last {
            if let Ok(p) = read(&file[..end]) {
                // All that may be missing is the head's second copy.
                assert!(!p.is_whole() || p == read(&file).unwrap(), "cut at {end}");
            }
        }
    }
}
