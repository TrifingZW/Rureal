//! Compiles the generated Gameplay Tag and collision modules as a consumer crate.
//!
//! These modules have no runtime dependency on Unreal, so a plain `rustc` invocation is
//! enough to prove that the generated identifiers, types and paths are valid Rust. The
//! fixture deliberately keeps the consumer in a separate crate root and references only
//! what a project would reference after `cargo xtask content` ran.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xtask::atomic::WriteOutcome::{self, Changed, Unchanged};
use xtask::content::{content, generate_catalogs, generate_collision, generate_gameplay_tags};

const TAG_HEADER: &str = "rureal-gameplay-tags\t1\n";
const COLLISION_HEADER: &str = "rureal-collision\t1\n";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("rureal-catalog-compile-{pid}-{now}-{id}"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).unwrap();
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn generate(&self, tag_snapshot: &Path, collision_snapshot: &Path) -> (PathBuf, PathBuf) {
        let tags = self.path("gameplay_tags.rs");
        let collision = self.path("collision.rs");
        assert_eq!(generate_gameplay_tags(tag_snapshot, &tags).unwrap(), Changed);
        assert_eq!(generate_collision(collision_snapshot, &collision).unwrap(), Changed);
        (tags, collision)
    }

    fn compile(&self, consumer: &Path, name: &str) -> Result<(), String> {
        let out_dir = self.0.join(format!("out-{name}"));
        fs::create_dir_all(&out_dir).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .arg("--crate-type=lib")
            .arg("--edition=2024")
            .arg(format!("--crate-name=rureal_catalog_consumer_{name}"))
            .arg("--out-dir")
            .arg(&out_dir)
            .arg(consumer)
            .output()
            .map_err(|error| format!("cannot run rustc: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_snapshots(fixture: &Fixture) -> (PathBuf, PathBuf) {
    let tags = fixture.write(
        "GameplayTags.tsv",
        &format!("{TAG_HEADER}tag\tRureal.Fixture.Catalog\ntag\tRureal.Fixture.Parent.Child\n"),
    );
    let collision = fixture.write(
        "Collision.tsv",
        &format!(
            "{COLLISION_HEADER}channel\tWorldStatic\t0\tobject\t0\n\
             channel\tRurealFixture\t7\ttrace\t1\n\
             profile\tBlockAll\nprofile\tRurealFixtureProfile\n"
        ),
    );
    (tags, collision)
}

#[test]
fn generated_catalogs_compile_when_consumed_from_another_crate_root() {
    let fixture = Fixture::new();
    let (tags, collision) = write_snapshots(&fixture);
    fixture.generate(&tags, &collision);

    let consumer = fixture.write(
        "consumer.rs",
        concat!(
            "// A consumer-only probe: every symbol below must exist in the generated modules.\n",
            "include!(\"gameplay_tags.rs\");\n",
            "include!(\"collision.rs\");\n",
            "\n",
            "#[allow(dead_code)]\n",
            "pub fn tag() -> &'static str { gameplay_tags::TAG_RUREAL_FIXTURE_CATALOG.as_str() }\n",
            "#[allow(dead_code)]\n",
            "pub fn channel() -> &'static str { collision::CHANNEL_RUREALFIXTURE.name }\n",
            "#[allow(dead_code)]\n",
            "pub fn profile() -> &'static str { collision::PROFILE_RUREALFIXTUREPROFILE.0 }\n",
        ),
    );
    fixture
        .compile(&consumer, "consumer")
        .unwrap_or_else(|diagnostics| panic!("generated catalogs do not compile:\n{diagnostics}"));
}

#[test]
fn compile_check_rejects_a_missing_generated_constant() {
    let fixture = Fixture::new();
    let (tags, collision) = write_snapshots(&fixture);
    fixture.generate(&tags, &collision);

    let consumer = fixture.write(
        "missing.rs",
        concat!(
            "include!(\"gameplay_tags.rs\");\n",
            "include!(\"collision.rs\");\n",
            "pub fn missing() -> &'static str { gameplay_tags::TAG_NOT_IN_SNAPSHOT.as_str() }\n",
        ),
    );
    let diagnostics = fixture.compile(&consumer, "missing").unwrap_err();
    assert!(
        diagnostics.contains("TAG_NOT_IN_SNAPSHOT"),
        "unexpected compiler output: {diagnostics}"
    );
}

#[test]
fn catalog_reexport_adds_entries_and_leaves_equal_bytes_untouched() {
    let fixture = Fixture::new();
    let (tags, collision) = write_snapshots(&fixture);
    let (tag_module, collision_module) = fixture.generate(&tags, &collision);
    assert!(fs::read_to_string(&tag_module).unwrap().contains("TAG_RUREAL_FIXTURE_CATALOG"));
    assert!(
        fs::read_to_string(&collision_module).unwrap().contains("PROFILE_RUREALFIXTUREPROFILE")
    );

    // A later export that adds an entry and removes none must replace the module.
    let old_tags = fs::read_to_string(&tags).unwrap();
    fs::write(&tags, format!("{old_tags}tag\tRureal.Fixture.Added\n")).unwrap();
    fs::write(
        &collision,
        format!(
            "{COLLISION_HEADER}channel\tWorldStatic\t0\tobject\t0\n\
             channel\tRurealFixture\t7\ttrace\t1\n\
             channel\tRurealAdded\t8\ttrace\t2\n\
             profile\tBlockAll\nprofile\tRurealFixtureProfile\nprofile\tRurealAddedProfile\n"
        ),
    )
    .unwrap();
    let tag_outcome: WriteOutcome = generate_gameplay_tags(&tags, &tag_module).unwrap();
    let collision_outcome: WriteOutcome =
        generate_collision(&collision, &collision_module).unwrap();
    assert_eq!(tag_outcome, Changed);
    assert_eq!(collision_outcome, Changed);
    let tags_source = fs::read_to_string(&tag_module).unwrap();
    let collision_source = fs::read_to_string(&collision_module).unwrap();
    assert!(tags_source.contains("TAG_RUREAL_FIXTURE_ADDED"));
    assert!(tags_source.contains("TAG_RUREAL_FIXTURE_CATALOG"));
    assert!(tags_source.contains("TAG_RUREAL_FIXTURE_PARENT_CHILD"));
    assert!(collision_source.contains("CHANNEL_RUREALADDED"));
    assert!(collision_source.contains("CHANNEL_RUREALFIXTURE"));
    assert!(collision_source.contains("PROFILE_RUREALADDEDPROFILE"));

    // Equal input must not rewrite either module, even when the snapshot was re-exported.
    let earlier = UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
    for path in [&tag_module, &collision_module] {
        fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(earlier).unwrap();
    }
    assert_eq!(generate_gameplay_tags(&tags, &tag_module).unwrap(), Unchanged);
    assert_eq!(generate_collision(&collision, &collision_module).unwrap(), Unchanged);
    for path in [&tag_module, &collision_module] {
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), earlier);
    }
}

/// Exercise the exact standalone consumer used by the Win64 runner without needing an editor.
/// Query slots change after deletion, while retired names still use their last live mappings.
#[test]
fn cooked_plan_is_compiled_from_the_current_and_last_live_modules() {
    let fixture = Fixture::new();
    let consumer = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/content_catalog_consumer.rs");
    let mut last_live = std::collections::BTreeMap::new();
    for (phase, live) in [
        ("baseline", &["Keep", "Old"][..]),
        ("add", &["Keep", "Old", "Added"][..]),
        ("rename", &["Keep", "New", "Added"][..]),
        ("delete", &["Keep", "Added"][..]),
    ] {
        let directory = fixture.path(phase);
        fs::create_dir(&directory).unwrap();
        let mut tags = format!("{TAG_HEADER}tag\tRureal.Catalog\n");
        let mut channels = String::from(COLLISION_HEADER);
        for (query, &key) in live.iter().enumerate() {
            let object = match key {
                "Keep" => 14,
                "Added" => 18,
                _ => 16,
            };
            let trace = object + 1;
            let prefix = format!("RurealCatalog{key}");
            tags.push_str(&format!("tag\tRureal.Catalog.{key}\n"));
            channels.push_str(&format!(
                "channel\t{prefix}Object\t{object}\tobject\t{query}\n\
                 channel\t{prefix}Trace\t{trace}\ttrace\t{query}\nprofile\t{prefix}Profile\n"
            ));
            last_live.insert(
                key,
                format!("Rureal.Catalog.{key}:{prefix}Object:{object}:{query}:{prefix}Trace:{trace}:{query}:{prefix}Profile"),
            );
        }
        fs::write(directory.join("GameplayTags.tsv"), tags).unwrap();
        fs::write(directory.join("Collision.tsv"), channels).unwrap();
        generate_catalogs(&directory, &directory.join("catalogs.rs")).unwrap();
        let executable = directory.join(format!("consumer{}", std::env::consts::EXE_SUFFIX));
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut compiler = Command::new(rustc);
        compiler
            .env("RUREAL_CATALOG_ROOT", &fixture.0)
            .args(["--edition=2024", "--cfg", &format!("catalog_{phase}")])
            .arg(&consumer);
        for key in ["Old", "New"] {
            if live.contains(&key) {
                continue;
            }
            let missing = Command::new(compiler.get_program())
                .args(compiler.get_args())
                .env("RUREAL_CATALOG_ROOT", &fixture.0)
                .arg("--cfg")
                .arg(format!("catalog_check_{}", key.to_ascii_lowercase()))
                .args(["--emit=metadata", "--error-format=json", "--out-dir"])
                .arg(&directory)
                .output()
                .unwrap();
            assert!(!missing.status.success());
            let diagnostics = String::from_utf8_lossy(&missing.stderr);
            let upper = key.to_ascii_uppercase();
            for symbol in [
                format!("TAG_RUREAL_CATALOG_{upper}"),
                format!("CHANNEL_RUREALCATALOG{upper}OBJECT"),
                format!("CHANNEL_RUREALCATALOG{upper}TRACE"),
                format!("PROFILE_RUREALCATALOG{upper}PROFILE"),
            ] {
                assert!(
                    diagnostics.lines().any(|line| {
                        let Ok(error) = serde_json::from_str::<serde_json::Value>(line) else {
                            return false;
                        };
                        error["code"]["code"] == "E0425"
                            && error["message"].as_str().is_some_and(|m| m.contains(&symbol))
                    }),
                    "expected missing {symbol}: {diagnostics}"
                );
            }
        }
        let compiled = compiler.arg("-o").arg(&executable).output().unwrap();
        assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
        let plan = directory.join("plan.txt");
        assert!(Command::new(executable).arg(&plan).status().unwrap().success());
        let mut expected = phase.to_owned();
        for key in ["Keep", "Old", "Added", "New"] {
            if let Some(row) = last_live.get(key) {
                expected.push_str(if live.contains(&key) {
                    "+live:"
                } else {
                    "+retired:"
                });
                expected.push_str(row);
            }
        }
        assert_eq!(fs::read_to_string(plan).unwrap(), expected);
    }
}

/// A bad second member must not expose even the valid changes from the first member.
#[test]
fn paired_catalogs_require_both_snapshots_and_commit_once() {
    let fixture = Fixture::new();
    let (tags, collision) = write_snapshots(&fixture);
    let output = fixture.path("catalogs.rs");
    let original_tags = fs::read_to_string(&tags).unwrap();
    let original_collision = fs::read_to_string(&collision).unwrap();
    for input in [&tags, &collision] {
        assert!(generate_catalogs(&fixture.0, input).unwrap_err().contains("different files"));
    }
    let alias = fixture.path("new").join("..").join("Collision.tsv");
    assert!(generate_catalogs(&fixture.0, &alias).is_err());
    assert_eq!(fs::read_to_string(&tags).unwrap(), original_tags);
    assert_eq!(fs::read_to_string(&collision).unwrap(), original_collision);
    fs::remove_file(&collision).unwrap();
    assert!(generate_catalogs(&fixture.0, &output).unwrap_err().contains("Collision.tsv"));
    assert!(!output.exists());
    fs::write(&collision, &original_collision).unwrap();
    content(vec![
        "catalogs".into(),
        fixture.0.to_str().unwrap().into(),
        output.to_str().unwrap().into(),
    ])
    .unwrap();
    let previous = fs::read_to_string(&output).unwrap();
    assert_eq!(previous.matches("// Generated by Rureal").count(), 1);
    let earlier = UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
    fs::OpenOptions::new().write(true).open(&output).unwrap().set_modified(earlier).unwrap();
    let generate = || generate_catalogs(&fixture.0, &output);
    fs::write(&tags, original_tags.replace('\n', "\r\n")).unwrap();
    assert_eq!(generate().unwrap(), Unchanged);
    let assert_preserved = || {
        assert_eq!(fs::read_to_string(&output).unwrap(), previous);
        assert_eq!(fs::metadata(&output).unwrap().modified().unwrap(), earlier);
    };
    assert_preserved();
    fs::write(&tags, format!("{original_tags}tag\tRureal_Fixture_Catalog\n")).unwrap();
    assert!(generate().unwrap_err().contains("TAG_RUREAL_FIXTURE_CATALOG"));
    assert_preserved();
    fs::write(&tags, format!("{original_tags}tag\tRureal.Fixture.Added\n")).unwrap();
    for (bad, expected) in [
        ("profile\tA-B\nprofile\tA_B\n", "PROFILE_A_B"),
        ("channel\tA-B\t1\ttrace\t1\nchannel\tA_B\t2\tobject\t1\n", "CHANNEL_A_B"),
        ("channel\tA\t1\ttrace\t1\nchannel\tB\t2\ttrace\t1\n", "duplicate collision"),
        ("profile\tCut", "complete"),
    ] {
        fs::write(&collision, format!("{COLLISION_HEADER}{bad}")).unwrap();
        assert!(generate().unwrap_err().contains(expected));
        assert_preserved();
    }
    fs::remove_file(&tags).unwrap();
    assert!(generate().unwrap_err().contains("GameplayTags.tsv"));
    assert_preserved();
}
