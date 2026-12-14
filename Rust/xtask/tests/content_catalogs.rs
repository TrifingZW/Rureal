use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::atomic::WriteOutcome::{self, Changed, Unchanged};
use xtask::content::{content, generate_collision, generate_string_tables};

const TABLES: &str = "rureal-string-tables\t1\n";
const COLLISION: &str = "rureal-collision\t1\n";

type Generator = fn(&Path, &Path) -> Result<WriteOutcome, String>;

struct Fixture {
    snapshot: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rureal-catalog-{pid}-{now}-{id}"));
        fs::create_dir(&dir).unwrap();
        Self {
            snapshot: dir.join("snapshot.tsv"),
            output: dir.join("out").join("catalog.rs"),
        }
    }

    fn write(&self, header: &str, rows: &str) {
        fs::write(&self.snapshot, format!("{header}{rows}")).unwrap();
    }

    fn run(&self, generate: Generator) -> Result<WriteOutcome, String> {
        generate(&self.snapshot, &self.output)
    }

    fn command(&self, category: &str) {
        content(vec![
            category.into(),
            self.snapshot.to_str().unwrap().into(),
            self.output.to_str().unwrap().into(),
        ])
        .unwrap();
    }

    fn source(&self) -> String {
        fs::read_to_string(&self.output).unwrap()
    }

    fn modified(&self) -> SystemTime {
        fs::metadata(&self.output).unwrap().modified().unwrap()
    }

    fn assert_rejected(&self, header: &str, generate: Generator, cases: &[(&str, &str)]) {
        let previous = self.source();
        let modified = self.modified();
        for (rows, expected) in cases {
            self.write(header, rows);
            let error = self.run(generate).unwrap_err();
            assert!(error.contains(expected), "expected {expected:?}, got {error}");
            assert_eq!(self.source(), previous);
            assert_eq!(self.modified(), modified);
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.snapshot.parent().unwrap());
    }
}

#[test]
fn string_tables_keep_full_ids_and_exact_keys_with_no_op_reexports() {
    let f = Fixture::new();
    let game = "table\t/Game/UI/Menu.Menu\n";
    let plugin = "table\t/MyPlugin/UI/Menu.Menu\n";
    let key = "key\t/Game/UI/Menu.Menu\tStart-Game\n";
    let escaped = "key\t/MyPlugin/UI/Menu.Menu\tLabel\\tA\\nB\\rC\\\\D\"\u{e9}\n";
    f.write(TABLES, &format!("{escaped}{game}{key}{plugin}"));
    f.command("string-tables");
    let source = f.source();
    let modified = f.modified();
    for expected in [
        "pub mod table_game_ui_menu_menu",
        "pub mod table_myplugin_ui_menu_menu",
        r#"StringTableId("/Game/UI/Menu.Menu")"#,
        r#"StringTableId("/MyPlugin/UI/Menu.Menu")"#,
        r#"key: "Start-Game""#,
        concat!(r#"key: "Label\tA\nB\rC\\D\""#, "\u{e9}\""),
    ] {
        assert!(source.contains(expected), "missing {expected:?} in {source}");
    }
    f.write(TABLES, &format!("{plugin}{key}{game}{escaped}"));
    assert_eq!(f.run(generate_string_tables).unwrap(), Unchanged);
    assert_eq!(f.source(), source);
    assert_eq!(f.modified(), modified);

    f.write(
        TABLES,
        concat!(
            "table\t/Game/UI/Renamed.Renamed\n",
            "key\t/Game/UI/Renamed.Renamed\tResume\n",
            "key\t/Game/UI/Renamed.Renamed\tQuit\n",
            "table\t/Game/UI/Empty.Empty\n",
        ),
    );
    assert_eq!(f.run(generate_string_tables).unwrap(), Changed);
    let source = f.source();
    for expected in
        ["table_game_ui_renamed_renamed", "KEY_RESUME", "KEY_QUIT", "table_game_ui_empty_empty"]
    {
        assert!(source.contains(expected));
    }
    for removed in ["table_game_ui_menu_menu", "table_myplugin_ui_menu_menu", "KEY_START_GAME"] {
        assert!(!source.contains(removed));
    }
}

/// Checks that portable line endings do not trigger a rewrite and that deleting the last table
/// replaces the full generated catalog, including its keys.
#[test]
fn string_tables_ignore_line_endings_and_clear_the_last_table() {
    let f = Fixture::new();
    let rows = "table\t/Game/UI/Menu.Menu\nkey\t/Game/UI/Menu.Menu\tResume\n";
    f.write(TABLES, rows);
    assert_eq!(f.run(generate_string_tables).unwrap(), Changed);
    let source = f.source();
    assert!(source.contains("KEY_RESUME"));
    let earlier = UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
    fs::OpenOptions::new().write(true).open(&f.output).unwrap().set_modified(earlier).unwrap();
    assert_eq!(f.modified(), earlier);

    fs::write(&f.snapshot, format!("{TABLES}{rows}").replace('\n', "\r\n")).unwrap();
    assert_eq!(f.run(generate_string_tables).unwrap(), Unchanged);
    assert_eq!(f.source(), source);
    assert_eq!(f.modified(), earlier);

    f.write(TABLES, "");
    assert_eq!(f.run(generate_string_tables).unwrap(), Changed);
    let empty = f.source();
    assert!(empty.contains("pub mod string_tables"));
    assert!(!empty.contains("table_game_ui_menu_menu") && !empty.contains("KEY_RESUME"));
    assert_eq!(f.run(generate_string_tables).unwrap(), Unchanged);
}

#[test]
fn string_tables_reject_stale_paths_duplicates_conflicts_and_bad_escapes() {
    let f = Fixture::new();
    f.write(TABLES, "table\t/Game/UI/Menu.Menu\n");
    assert_eq!(f.run(generate_string_tables).unwrap(), Changed);
    f.assert_rejected(
        TABLES,
        generate_string_tables,
        &[
            ("table\t/Game/UI/Menu.Menu", "complete"),
            ("table\t/Game/UI/Menu.Menu:Subobject\n", "object path"),
            ("table\t/Game//Menu.Menu\n", "object path"),
            ("table\t/Game/Menu.Menu\ntable\t/game/Menu.Menu\n", "conflicts"),
            ("table\t/Game/A_B.Menu\ntable\t/Game/A-B.Menu\n", "conflicts"),
            ("table\t/Game/UI/Menu.Menu\nkey\t/Game/UI/Old.Old\tStart\n", "no matching table"),
            ("key\t/Game/UI/Menu.Menu\tBad\\q\n", "invalid String Table key"),
            ("key\t/Game/UI/Menu.Menu\t\n", "invalid String Table key"),
            ("key\t/Game/UI/Menu.Menu\tBad\0Key\n", "invalid String Table key"),
            (
                "table\t/Game/Menu.Menu\nkey\t/Game/Menu.Menu\tA-B\nkey\t/Game/Menu.Menu\tA_B\n",
                "conflicts",
            ),
            (
                "table\t/Game/Menu.Menu\nkey\t/Game/Menu.Menu\tA\nkey\t/Game/Menu.Menu\tA\n",
                "conflicts",
            ),
        ],
    );
}

#[test]
fn collision_maps_distinct_query_spaces_and_replaces_removed_ids() {
    let f = Fixture::new();
    let object = "channel\tWorldStatic\t0\tobject\t0\n";
    let trace = "channel\tVisibility\t3\ttrace\t0\n";
    let custom = "channel\tInteract-Ray\t63\ttrace\t1\n";
    let profiles = "profile\tBlockAll\nprofile\tInteract-Ray\n";
    f.write(COLLISION, &format!("{custom}{profiles}{trace}{object}"));
    f.command("collision");
    let source = f.source();
    let modified = f.modified();
    for expected in [
        "CHANNEL_WORLDSTATIC: CollisionChannel",
        "channel: 0, query: CollisionQuery::Object(0)",
        "channel: 3, query: CollisionQuery::Trace(0)",
        "channel: 63, query: CollisionQuery::Trace(1)",
        r#"PROFILE_INTERACT_RAY: CollisionProfileId = CollisionProfileId("Interact-Ray");"#,
    ] {
        assert!(source.contains(expected), "missing {expected:?} in {source}");
    }
    f.write(COLLISION, &format!("{object}{trace}{custom}{profiles}"));
    assert_eq!(f.run(generate_collision).unwrap(), Unchanged);
    assert_eq!(f.source(), source);
    assert_eq!(f.modified(), modified);

    f.write(COLLISION, &format!("{trace}channel\tInteract\t14\tobject\t0\nprofile\tOverlapOnly\n"));
    assert_eq!(f.run(generate_collision).unwrap(), Changed);
    let source = f.source();
    assert!(source.contains("CHANNEL_INTERACT: CollisionChannel"));
    assert!(source.contains("PROFILE_OVERLAPONLY"));
    for removed in ["WORLDSTATIC", "INTERACT_RAY", "PROFILE_BLOCKALL"] {
        assert!(!source.contains(removed));
    }
}

/// Config edits may change the mapping without changing a single Rust identifier.
#[test]
fn collision_remaps_a_surviving_name_and_can_retire_the_last_channel() {
    let f = Fixture::new();
    f.write(COLLISION, "channel\tSensor\t14\tobject\t6\nprofile\tSensor\n");
    assert_eq!(f.run(generate_collision).unwrap(), Changed);
    f.write(COLLISION, "channel\tSensor\t15\ttrace\t2\nprofile\tSensor\n");
    assert_eq!(f.run(generate_collision).unwrap(), Changed);
    let changed = f.source();
    assert!(changed.contains("channel: 15, query: CollisionQuery::Trace(2)"));
    assert!(!changed.contains("CollisionQuery::Object(6)"));
    assert!(changed.contains("PROFILE_SENSOR"));
    fs::write(&f.snapshot, [0xff, 0xfe]).unwrap();
    assert!(f.run(generate_collision).unwrap_err().contains("cannot read"));
    assert_eq!(f.source(), changed);
    f.write(COLLISION, "");
    assert_eq!(f.run(generate_collision).unwrap(), Changed);
    assert!(!f.source().contains("SENSOR"));
    assert_eq!(f.run(generate_collision).unwrap(), Unchanged);
}

#[test]
fn collision_rejects_invalid_enum_slots_and_conflicts_without_overwriting() {
    let f = Fixture::new();
    f.write(COLLISION, "profile\tBlockAll\n");
    assert_eq!(f.run(generate_collision).unwrap(), Changed);
    f.assert_rejected(
        COLLISION,
        generate_collision,
        &[
            ("channel\tA\t0\toverlap\t0\n", "invalid collision record"),
            ("channel\t\t0\tobject\t0\n", "invalid collision record"),
            ("channel\tA\t64\tobject\t0\n", "invalid collision channel index"),
            ("channel\tA\t0\ttrace\t64\n", "invalid collision query index"),
            ("channel\tA\t-1\ttrace\t0\n", "invalid collision channel index"),
            ("channel\tA\t0\ttrace\t+1\n", "invalid collision query index"),
            ("channel\tA\t0\tobject\t0\nchannel\tB\t0\ttrace\t0\n", "duplicate collision"),
            ("channel\tA\t0\ttrace\t0\nchannel\tB\t1\ttrace\t0\n", "duplicate collision"),
            ("channel\tA-B\t0\tobject\t0\nchannel\tA_B\t1\tobject\t1\n", "conflicts"),
            ("profile\tOverlap\nprofile\toverlap\n", "conflicts"),
            ("profile\tNone\n", "invalid collision record"),
            ("profile\t\n", "invalid collision record"),
            ("profile\tTruncated", "complete"),
        ],
    );
}
