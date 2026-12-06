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
    assert!(dir.join(format!("savegame-{id}.bin")).exists());
    assert_eq!(store.savegames()[0].level, 1);

    let (loaded, loaded_extras) = store.load(&id, 60.0).unwrap();
    assert_eq!(loaded.to_dump(&loaded_extras), world.to_dump(&extras));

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
    assert!(!dir.join(format!("savegame-{id}.bin")).exists());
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
