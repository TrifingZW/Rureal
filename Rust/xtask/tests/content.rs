use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::atomic::WriteOutcome::{Changed, Unchanged};
use xtask::content::{content, generate_gameplay_tags, generate_primary_assets};

const TAG_HEADER: &str = "rureal-gameplay-tags\t1\n";
const HEADER: &str = "rureal-primary-assets\t1\n";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("rureal-content-{pid}-{now}-{id}"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, rows: &str) {
        fs::write(self.snapshot(), format!("{HEADER}{rows}")).unwrap();
    }

    fn write_tags(&self, rows: &str) {
        fs::write(self.snapshot(), format!("{TAG_HEADER}{rows}")).unwrap();
    }

    fn snapshot(&self) -> PathBuf {
        self.0.join("snapshot.tsv")
    }

    fn output(&self) -> PathBuf {
        self.0.join("out").join("generated.rs")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn renders_deterministically_and_does_not_touch_unchanged_output() {
    let fixture = Fixture::new();
    let class = "asset\tQuest\tA-Quest\t/MyPlugin/Quests/AQuest.AQuest_C\n";
    let object = "asset\tQuest\t9\t/Game/Quests/Nine.Nine\n";
    let types = "type\tQuest\ntype\tEmpty\n";
    fixture.write(&format!("{class}{types}{object}"));
    assert_eq!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap(), Changed);
    let source = fs::read_to_string(fixture.output()).unwrap();
    let modified = fs::metadata(fixture.output()).unwrap().modified().unwrap();
    assert!(source.contains("pub mod type_empty"));
    assert!(source.contains("pub const TYPE: &str = \"Quest\";"));
    assert!(source.contains("pub const ASSET_A_QUEST: super::PrimaryAsset"));
    assert!(source.contains("object_path: \"/MyPlugin/Quests/AQuest.AQuest_C\""));
    assert!(source.contains("pub const ASSET_9: super::PrimaryAsset"));

    fixture.write(&format!("{object}{class}{types}"));
    assert_eq!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap(), Unchanged);
    assert_eq!(fs::read_to_string(fixture.output()).unwrap(), source);
    assert_eq!(fs::metadata(fixture.output()).unwrap().modified().unwrap(), modified);
}

#[test]
fn reexport_replaces_renamed_and_deleted_entries() {
    let fixture = Fixture::new();
    fixture.write(concat!(
        "type\tQuest\ntype\tObsolete\n",
        "asset\tQuest\tBefore\t/Game/Before.Before\n",
        "asset\tQuest\tDeleted\t/Game/Deleted.Deleted\n",
    ));
    generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap();
    fixture.write(concat!(
        "type\tQuest\n",
        "asset\tQuest\tAfter\t/Game/After.After\n",
        "asset\tQuest\tNew\t/Game/New.New\n",
    ));
    assert_eq!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap(), Changed);
    let source = fs::read_to_string(fixture.output()).unwrap();
    for removed in ["ASSET_BEFORE", "ASSET_DELETED", "type_obsolete", "/Game/Before.Before"] {
        assert!(!source.contains(removed), "kept stale {removed}");
    }
    for added in ["ASSET_AFTER", "ASSET_NEW", "/Game/After.After"] {
        assert!(source.contains(added), "missing {added}");
    }

    fixture.write("");
    assert_eq!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap(), Changed);
    assert!(!fs::read_to_string(fixture.output()).unwrap().contains("type_quest"));
}

#[test]
fn invalid_input_never_replaces_the_previous_output() {
    let fixture = Fixture::new();
    fixture.write("type\tQuest\n");
    generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap();
    let previous = fs::read(fixture.output()).unwrap();

    for (rows, diagnostic) in [
        ("type\tQuest", "complete"),
        ("type\tQuest\ntype\tquest\n", "conflicts"),
        ("type\tQuest-Line\ntype\tQuest_Line\n", "conflicts"),
        ("type\tQuest\nasset\tquest\tA\t/Game/A.A\n", "no matching type"),
        ("type\tQuest\nasset\tQuest\tA\tGame/A.A\n", "invalid top-level object path"),
        ("type\tQuest\nasset\tQuest\tA\t/Game/A.A:Sub\n", "invalid top-level object path"),
        ("type\tQuest\nasset\tQuest\tA\t/Game//A.A\n", "invalid top-level object path"),
        (
            concat!(
                "type\tQuest\n",
                "asset\tQuest\tA-B\t/Game/A.A\n",
                "asset\tQuest\tA_B\t/Game/B.B\n"
            ),
            "conflicts",
        ),
    ] {
        fixture.write(rows);
        let error = generate_primary_assets(&fixture.snapshot(), &fixture.output()).unwrap_err();
        assert!(error.contains(diagnostic), "{error}");
        assert_eq!(fs::read(fixture.output()).unwrap(), previous);
    }

    fs::write(fixture.snapshot(), "rureal-primary-assets\t2\n").unwrap();
    assert!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).is_err());
    fs::remove_file(fixture.snapshot()).unwrap();
    assert!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).is_err());
    assert_eq!(fs::read(fixture.output()).unwrap(), previous);
}

#[test]
fn gameplay_tags_render_typed_constants_and_skip_unchanged_writes() {
    let fixture = Fixture::new();
    let parent = "tag\tQuest\n";
    let child = "tag\tQuest.First-Quest\n";
    let digit = "tag\t9\n";
    fixture.write_tags(&format!("{child}{digit}{parent}"));
    assert_eq!(generate_gameplay_tags(&fixture.snapshot(), &fixture.output()).unwrap(), Changed);
    let source = fs::read_to_string(fixture.output()).unwrap();
    let modified = fs::metadata(fixture.output()).unwrap().modified().unwrap();
    assert!(source.contains("pub struct GameplayTagId(&'static str);"));
    let mut constants = source.lines().filter(|line| line.starts_with("    pub const TAG_"));
    for expected in [
        "    pub const TAG_9: GameplayTagId = GameplayTagId(\"9\");",
        "    pub const TAG_QUEST: GameplayTagId = GameplayTagId(\"Quest\");",
        "    pub const TAG_QUEST_FIRST_QUEST: GameplayTagId = GameplayTagId(\"Quest.First-Quest\");",
    ] {
        assert_eq!(constants.next(), Some(expected));
    }
    assert_eq!(constants.next(), None);

    fixture.write_tags(&format!("{parent}{child}{digit}"));
    assert_eq!(generate_gameplay_tags(&fixture.snapshot(), &fixture.output()).unwrap(), Unchanged);
    assert_eq!(fs::read_to_string(fixture.output()).unwrap(), source);
    assert_eq!(fs::metadata(fixture.output()).unwrap().modified().unwrap(), modified);
}

#[test]
fn gameplay_tag_command_replaces_renamed_and_deleted_entries() {
    let fixture = Fixture::new();
    let run = || {
        content(vec![
            "gameplay-tags".into(),
            fixture.snapshot().to_str().unwrap().into(),
            fixture.output().to_str().unwrap().into(),
        ])
        .unwrap();
    };
    fixture.write_tags("tag\tQuest.Before\ntag\tQuest.Deleted\n");
    run();
    fixture.write_tags("tag\tQuest.After\ntag\tQuest.New\n");
    run();
    let source = fs::read_to_string(fixture.output()).unwrap();
    assert!(source.contains("TAG_QUEST_AFTER") && source.contains("TAG_QUEST_NEW"));
    assert!(!source.contains("TAG_QUEST_BEFORE") && !source.contains("TAG_QUEST_DELETED"));

    fixture.write_tags("");
    run();
    assert!(!fs::read_to_string(fixture.output()).unwrap().contains("pub const TAG_"));
}

#[test]
fn invalid_gameplay_tags_never_replace_the_previous_output() {
    let fixture = Fixture::new();
    fixture.write_tags("tag\tQuest\n");
    generate_gameplay_tags(&fixture.snapshot(), &fixture.output()).unwrap();
    let previous = fs::read(fixture.output()).unwrap();

    for (rows, diagnostic) in [
        ("tag\tQuest", "complete"),
        ("type\tQuest\n", "line 2: invalid"),
        ("tag\t\n", "line 2: invalid"),
        ("tag\tQuest\textra\n", "line 2: invalid"),
        ("tag\tQuest\u{7f}\n", "line 2: invalid"),
        ("tag\tQuest..First\n", "line 2: invalid"),
        ("tag\tNone\n", "line 2: invalid"),
        ("tag\tQuest\ntag\tQuest\n", "line 3: gameplay tag"),
        ("tag\tQuest\ntag\tquest\n", "Rust constant TAG_QUEST"),
        ("tag\tQuest.First-Quest\ntag\tQuest_First_Quest\n", "Rust constant TAG_QUEST_FIRST_QUEST"),
    ] {
        fixture.write_tags(rows);
        let error = generate_gameplay_tags(&fixture.snapshot(), &fixture.output()).unwrap_err();
        assert!(error.contains(diagnostic), "{error}");
        assert_eq!(fs::read(fixture.output()).unwrap(), previous);
    }

    fs::write(fixture.snapshot(), "rureal-gameplay-tags\t2\n").unwrap();
    assert!(
        generate_gameplay_tags(&fixture.snapshot(), &fixture.output()).unwrap_err().contains("v1")
    );
    assert!(generate_primary_assets(&fixture.snapshot(), &fixture.output()).is_err());
    assert_eq!(fs::read(fixture.output()).unwrap(), previous);
}
