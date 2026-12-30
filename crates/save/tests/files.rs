//! Savegame files against shapez CE's: files written the way upstream
//! writes them (`tools/oracle/gen_savegame_files.py`: an independent
//! msgpack encoder and the `CompressionStream("gzip")` web API) load here,
//! and files written here read back through the web API's
//! `DecompressionStream("gzip")` (when Node is installed).

use std::path::PathBuf;
use std::process::{Command, Stdio};

use shapez_save::file::{SAVEGAMES_LIST_VERSION, pack};
use shapez_save::{FileError, SaveStore, SavegameData, SavegameList, StoreError};
use shapez_sim::World;
use shapez_sim::save::{Object, SaveExtras, Value, msgpack};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shapez-save-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn reads_a_savegame_written_like_upstream() {
    let data = SavegameData::from_bytes(&fixture("savegame_ce.bin")).unwrap();
    assert_eq!(data.last_update, 1_764_950_400_000.0);
    assert!(data.mods.is_empty());
    let dump = data.dump.unwrap();
    let (world, extras) = World::from_dump(&dump, 60.0).unwrap();
    assert!(world.entities.iter().count() > 40);
    assert_eq!(extras.waypoints.len(), 1);
    // Writing it again keeps the game exactly.
    let again = SavegameData::from_bytes(&data_with(dump.clone()).to_bytes()).unwrap();
    assert_eq!(again.dump, Some(dump));
}

fn data_with(dump: Value) -> SavegameData {
    SavegameData {
        dump: Some(dump),
        last_update: 1.0,
        mods: Vec::new(),
    }
}

#[test]
fn reads_and_migrates_an_older_savegame_list() {
    let list = SavegameList::from_bytes(&fixture("savegames_ce.bin")).unwrap();
    assert_eq!(list.savegames.len(), 2);
    assert_eq!(list.savegames[0].level, 14);
    assert_eq!(list.savegames[0].name, None);
    let again = SavegameList::from_bytes(&list.to_bytes()).unwrap();
    assert_eq!(again, list);
    let decoded =
        msgpack::decode(&shapez_save::gzip::decompress(&list.to_bytes()).unwrap()).unwrap();
    assert_eq!(
        decoded.as_object().unwrap().get("version"),
        Some(&Value::Number(f64::from(SAVEGAMES_LIST_VERSION)))
    );
}

#[test]
fn refuses_other_versions_and_damage() {
    let with_version = |v: f64| {
        pack(
            &Object::new()
                .with("dump", Value::Null)
                .with("lastUpdate", 0u64.into())
                .with("version", v.into())
                .with("mods", Value::Array(vec![]))
                .into(),
        )
    };
    assert_eq!(
        SavegameData::from_bytes(&with_version(1011.0)),
        Err(FileError::Newer(1011))
    );
    assert_eq!(
        SavegameData::from_bytes(&with_version(1009.0)),
        Err(FileError::Older(1009))
    );
    assert!(matches!(
        SavegameData::from_bytes(&with_version(1010.5)),
        Err(FileError::Invalid(_))
    ));
    assert_eq!(
        SavegameData::from_bytes(&with_version(1010.0))
            .unwrap()
            .dump,
        None
    );
    let mut file = fixture("savegame_ce.bin");
    let middle = file.len() / 2;
    file[middle] ^= 0x55;
    assert!(SavegameData::from_bytes(&file).is_err());
    assert!(matches!(
        SavegameData::from_bytes(b"{\"version\":1010}"),
        Err(FileError::Gzip(_))
    ));
}

#[test]
fn a_savegame_folder_saves_loads_renames_and_deletes() {
    let dir = temp_dir("store");
    let mut store = SaveStore::open(&dir).unwrap();
    assert!(store.savegames().is_empty());

    let mut world = World::new_game(1234, 60.0, Default::default());
    for _ in 0..120 {
        world.tick();
    }
    let extras = SaveExtras::default();
    let id = store.create(&world, &extras).unwrap();
    store.flush().unwrap();
    assert!(dir.join(format!("savegame-{id}.shapez")).exists());
    assert!(dir.join("savegames.json").exists());
    assert_eq!(store.savegames()[0].level, 1);

    let loaded = store.load(&id, 60.0).unwrap();
    assert!(loaded.report.is_empty());
    assert_eq!(loaded.world.to_dump(&loaded.extras), world.to_dump(&extras));

    store.rename(&id, Some("first factory".into())).unwrap();
    let reopened = SaveStore::open(&dir).unwrap();
    assert_eq!(
        reopened.savegames()[0].name.as_deref(),
        Some("first factory")
    );

    let imported = store.import(&fixture("savegame_ce.bin")).unwrap();
    assert_eq!(store.savegames().len(), 2);
    assert_eq!(store.savegames()[0].internal_id, imported, "newest first");
    store.load(&imported, 60.0).unwrap();

    store.delete(&id).unwrap();
    assert!(!dir.join(format!("savegame-{id}.shapez")).exists());
    assert!(!store.backups_of(&id).exists());
    assert!(matches!(store.load(&id, 60.0), Err(StoreError::Io(..))));
    assert_eq!(SaveStore::open(&dir).unwrap().savegames().len(), 1);
    // No temporary files are left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn keeps_only_the_thirty_newest() {
    let dir = temp_dir("trim");
    let mut store = SaveStore::open(&dir).unwrap();
    let world = World::new_game(1, 60.0, Default::default());
    let mut ids = Vec::new();
    for _ in 0..32 {
        ids.push(store.create(&world, &SaveExtras::default()).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(store.savegames().len(), 30);
    store.flush().unwrap();
    for old in &ids[..2] {
        assert!(!store.path_of(old).exists(), "oldest savegames are deleted");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Our gzip through the web API upstream reads files with.
#[test]
fn upstream_decompression_reads_our_files() {
    let script = "const chunks = []; for await (const c of process.stdin) chunks.push(c); \
                  const out = new Response(new Blob([Buffer.concat(chunks)]).stream() \
                  .pipeThrough(new DecompressionStream('gzip'))); \
                  process.stdout.write(Buffer.from(await out.arrayBuffer()));";
    let world = World::new_game(1234, 60.0, Default::default());
    let data = data_with(world.to_dump(&SaveExtras::default()));
    let file = data.to_bytes();
    let child = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        eprintln!("node isn't installed: skipping the DecompressionStream check");
        return;
    };
    use std::io::Write;
    child.stdin.take().unwrap().write_all(&file).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "DecompressionStream refused our file");
    assert_eq!(out.stdout, shapez_save::gzip::decompress(&file).unwrap());
}

#[test]
fn reads_app_settings_written_by_upstream() {
    // `app_settings.bin` from shapez CE's desktop build, defaults after its
    // first start (the language detected as English).
    let bytes = fixture("app_settings_ce.bin");
    let s = shapez_save::AppSettings::from_bytes(&bytes).unwrap();
    assert_eq!(s.enum_id("language"), "en");
    assert_eq!(s.enum_id("uiScale"), "regular");
    assert!(s.bool("fullscreen"));
    assert_eq!(s.range("mapResourcesScale"), 0.5);
    // Written back, it's the same settings in the same order.
    let again = shapez_save::file::unpack(&s.to_bytes()).unwrap();
    assert_eq!(again, shapez_save::file::unpack(&bytes).unwrap());
}

/// Each piece of the store's work, on a small game.
fn small_game(ticks: u32) -> World {
    let mut world = World::new_game(1234, 60.0, Default::default());
    for _ in 0..ticks {
        world.tick();
    }
    world
}

#[test]
fn a_folder_from_shapez_ce_opens_and_moves_to_our_file_when_saved() {
    let dir = temp_dir("legacy");
    std::fs::create_dir_all(&dir).unwrap();
    // A CE folder: the list and one game, both upstream's binary files.
    let mut list = SavegameList::default();
    list.savegames.push(shapez_save::SavegameMetadata {
        internal_id: "ce-game".into(),
        last_update: 5.0,
        version: 1010,
        level: 1,
        name: Some("from ce".into()),
    });
    std::fs::write(dir.join("savegames.bin"), list.to_bytes()).unwrap();
    std::fs::write(dir.join("savegame-ce-game.bin"), fixture("savegame_ce.bin")).unwrap();

    let mut store = SaveStore::open(&dir).unwrap();
    assert_eq!(store.savegames()[0].name.as_deref(), Some("from ce"));
    let loaded = store.load("ce-game", 60.0).unwrap();
    assert!(loaded.report.is_empty());
    store
        .save("ce-game", &loaded.world, &loaded.extras)
        .unwrap();
    store.flush().unwrap();
    assert!(dir.join("savegame-ce-game.shapez").exists());
    assert!(!dir.join("savegame-ce-game.bin").exists());
    assert!(store.backups_of("ce-game").join("original.bin").exists());
    // The list is text now, names kept; the old list is left alone.
    let reopened = SaveStore::open(&dir).unwrap();
    assert_eq!(reopened.savegames()[0].name.as_deref(), Some("from ce"));
    assert!(dir.join("savegames.bin").exists());
    // Export is still upstream's file, which CE imports.
    let exported = store.export("ce-game").unwrap();
    let back = SavegameData::from_bytes(&exported).unwrap();
    assert_eq!(back.dump, Some(loaded.world.to_dump(&loaded.extras)));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_keeps_the_previous_save_and_timed_snapshots() {
    let dir = temp_dir("backups");
    let mut store = SaveStore::open(&dir).unwrap();
    let world = small_game(10);
    let id = store.create(&world, &SaveExtras::default()).unwrap();
    for _ in 0..3 {
        store.save(&id, &world, &SaveExtras::default()).unwrap();
    }
    store.flush().unwrap();
    let backups = store.backups_of(&id);
    assert!(backups.join("previous.shapez").exists());
    // Saved within a minute: one snapshot so far.
    let snapshots = std::fs::read_dir(&backups)
        .unwrap()
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name().into_string().unwrap();
            name.chars().next().unwrap().is_ascii_digit()
        })
        .count();
    assert_eq!(snapshots, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_save_is_repaired_and_kept_as_it_was() {
    let dir = temp_dir("damaged");
    let mut store = SaveStore::open(&dir).unwrap();
    let imported = store.import(&fixture("savegame_ce.bin")).unwrap();
    let path = store.path_of(&imported);
    // As a version that saved readable text left it.
    let text = shapez_save::text::to_text(&store.read(&imported).unwrap());
    let n = text.lines().filter(|l| l.starts_with("{\"uid\":")).count();
    // Damage one building's line (not a belt's: belts are codes 1 to 3).
    let victim = text
        .lines()
        .find(|l| {
            l.starts_with("{\"uid\":")
                && !l.contains("\"code\":1,")
                && !l.contains("\"code\":2,")
                && !l.contains("\"code\":3,")
        })
        .unwrap()
        .to_owned();
    std::fs::write(&path, text.replace(&victim, &victim[..victim.len() / 2])).unwrap();

    let loaded = store.load(&imported, 60.0).unwrap();
    assert_eq!(loaded.world.entities.len(), n - 1);
    assert_eq!(
        loaded.report,
        vec!["1 building could not be read".to_string()]
    );
    store.flush().unwrap();
    let kept: Vec<String> = std::fs::read_dir(store.backups_of(&imported))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("damaged-"))
        .collect();
    assert_eq!(kept.len(), 1, "the damaged file is kept");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A game saved as readable text (versions up to December 2026) opens, and
/// is today's file once saved again, with the text kept as its backup.
#[test]
fn an_older_text_save_opens_and_goes_on() {
    let dir = temp_dir("older-text");
    let mut store = SaveStore::open(&dir).unwrap();
    let id = store.import(&fixture("savegame_ce.bin")).unwrap();
    let path = store.path_of(&id);
    let data = store.read(&id).unwrap();
    let text = shapez_save::text::to_text(&data);
    std::fs::write(&path, &text).unwrap();

    let loaded = store.load(&id, 60.0).unwrap();
    assert!(loaded.report.is_empty());
    assert_eq!(store.read(&id).unwrap(), data);
    store.save(&id, &loaded.world, &loaded.extras).unwrap();
    store.flush().unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert!(shapez_save::packed::is_packed(&saved));
    assert!(saved.len() * 4 < text.len());
    let previous = store.backups_of(&id).join("previous.shapez");
    assert_eq!(std::fs::read_to_string(previous).unwrap(), text);
    let again = store.load(&id, 60.0).unwrap();
    assert_eq!(
        again.world.to_dump(&again.extras),
        World::from_dump(&loaded.world.to_dump(&loaded.extras), 60.0)
            .map(|(w, e)| w.to_dump(&e))
            .unwrap()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A factory of `side` by `side` of the benchmark's loops, running.
fn factory(side: i32, ticks: u32) -> World {
    use shapez_sim::bench;
    let mut world = World::with_defaults(7);
    for op in &bench::build(side) {
        bench::apply(&mut world, op);
    }
    for _ in 0..ticks {
        world.tick();
    }
    world
}

/// Part of a big save lost: its last whole backup loads. Without one, what
/// is left of it does.
#[test]
fn a_save_that_lost_a_block_falls_back_to_a_whole_backup() {
    let dir = temp_dir("lost-block");
    let mut store = SaveStore::open(&dir).unwrap();
    let mut world = factory(12, 300);
    let extras = SaveExtras::default();
    let id = store.create(&world, &extras).unwrap();
    let first = world.to_dump(&extras);
    for _ in 0..60 {
        world.tick();
    }
    store.save(&id, &world, &extras).unwrap();
    store.flush().unwrap();
    let path = store.path_of(&id);
    let mut bytes = std::fs::read(&path).unwrap();
    // In the middle: a block of buildings.
    let at = bytes.len() / 2;
    bytes[at] ^= 1;
    std::fs::write(&path, &bytes).unwrap();

    let loaded = store.load(&id, 60.0).unwrap();
    assert_eq!(loaded.report.len(), 1, "{:?}", loaded.report);
    assert!(
        loaded.report[0].starts_with("part of the save file was lost, so the backup from"),
        "{:?}",
        loaded.report
    );
    let (expected, _) = World::from_dump(&first, 60.0).unwrap();
    assert_eq!(
        loaded.world.to_dump(&loaded.extras),
        expected.to_dump(&extras)
    );
    let damaged = |store: &SaveStore| {
        std::fs::read_dir(store.backups_of(&id))
            .unwrap()
            .filter_map(|e| e.unwrap().file_name().into_string().ok())
            .filter(|n| n.starts_with("damaged-"))
            .count()
    };
    assert_eq!(damaged(&store), 1, "the damaged file is kept");

    std::fs::remove_dir_all(store.backups_of(&id)).unwrap();
    let loaded = store.load(&id, 60.0).unwrap();
    assert!(
        loaded.report[0].contains("could not be read"),
        "{:?}",
        loaded.report
    );
    let left = loaded.world.entities.len();
    assert!(left > 0 && left < world.entities.len(), "{left}");
    assert_eq!(damaged(&store), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Where a crash can stop a save: with the new file half written under its
/// temporary name, or (in versions up to December 2026) between the old file
/// moving to the backups and the new one taking its place.
#[test]
fn a_crash_while_saving_never_loses_the_old_save() {
    let dir = temp_dir("crash");
    let mut store = SaveStore::open(&dir).unwrap();
    let world = factory(3, 100);
    let id = store.create(&world, &SaveExtras::default()).unwrap();
    store.flush().unwrap();
    let path = store.path_of(&id);
    let bytes = std::fs::read(&path).unwrap();
    let game = |store: &SaveStore| {
        let l = store.load(&id, 60.0).unwrap();
        (l.world.to_dump(&l.extras), l.report)
    };
    let (sound, _) = game(&store);

    let name = path.file_name().unwrap().to_str().unwrap();
    std::fs::write(
        dir.join(format!(".{name}.1.tmp")),
        &bytes[..bytes.len() / 2],
    )
    .unwrap();
    assert_eq!(
        game(&SaveStore::open(&dir).unwrap()),
        (sound.clone(), vec![])
    );

    std::fs::rename(&path, store.backups_of(&id).join("previous.shapez")).unwrap();
    let (dump, report) = game(&SaveStore::open(&dir).unwrap());
    assert!(dump == sound);
    assert!(
        report[0].starts_with("the save file is missing"),
        "{report:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A loaded game goes on exactly as the saved one's own dump would, whatever
/// the factory: this is the state hash the benchmark checks.
#[test]
fn a_loaded_game_goes_on_like_the_saved_one() {
    use shapez_sim::bench::state_hash;
    let dir = temp_dir("goes-on");
    let mut store = SaveStore::open(&dir).unwrap();
    for (side, ticks) in [(1, 0), (4, 1000), (13, 777)] {
        let world = factory(side, ticks);
        let extras = SaveExtras::default();
        let id = store.create(&world, &extras).unwrap();
        let mut loaded = store.load(&id, 60.0).unwrap().world;
        let (mut expected, _) = World::from_dump(&world.to_dump(&extras), 60.0).unwrap();
        for _ in 0..600 {
            loaded.tick();
            expected.tick();
        }
        assert_eq!(state_hash(&loaded), state_hash(&expected), "side {side}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_lost_or_unreadable_save_falls_back_to_its_backup() {
    let dir = temp_dir("fallback");
    let mut store = SaveStore::open(&dir).unwrap();
    let first = small_game(60);
    let id = store.create(&first, &SaveExtras::default()).unwrap();
    store
        .save(&id, &small_game(120), &SaveExtras::default())
        .unwrap();
    store.flush().unwrap();
    let path = store.path_of(&id);

    // Garbage in place of the save: the save before it loads.
    std::fs::write(&path, b"\x00\x01 not a save").unwrap();
    let loaded = store.load(&id, 60.0).unwrap();
    assert_eq!(
        loaded.world.to_dump(&loaded.extras),
        first.to_dump(&SaveExtras::default())
    );
    assert!(
        loaded.report[0].starts_with("the save file could not be read, so the backup from"),
        "{:?}",
        loaded.report
    );

    // The file gone altogether.
    std::fs::remove_file(&path).unwrap();
    let loaded = store.load(&id, 60.0).unwrap();
    assert!(
        loaded.report[0].starts_with("the save file is missing"),
        "{:?}",
        loaded.report
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_lost_list_is_rebuilt_from_the_games() {
    let dir = temp_dir("lostlist");
    let mut store = SaveStore::open(&dir).unwrap();
    let a = store
        .create(&small_game(1), &SaveExtras::default())
        .unwrap();
    let b = store.import(&fixture("savegame_ce.bin")).unwrap();
    store.flush().unwrap();
    drop(store);
    std::fs::write(
        dir.join("savegames.json"),
        "{\"version\": 1002, \"savegames\": [\n{\"inter",
    )
    .unwrap();
    let store = SaveStore::open(&dir).unwrap();
    let mut ids: Vec<&str> = store
        .savegames()
        .iter()
        .map(|g| g.internal_id.as_str())
        .collect();
    ids.sort();
    let mut expected = vec![a.as_str(), b.as_str()];
    expected.sort();
    assert_eq!(ids, expected);
    assert!(store.load(&b, 60.0).is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn imports_take_shapez_files_too() {
    let dir = temp_dir("import-text");
    let mut store = SaveStore::open(&dir).unwrap();
    let id = store.import(&fixture("savegame_ce.bin")).unwrap();
    let text = std::fs::read(store.path_of(&id)).unwrap();
    let again = store.import(&text).unwrap();
    assert_eq!(
        store.read(&again).unwrap().dump,
        store.read(&id).unwrap().dump
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
