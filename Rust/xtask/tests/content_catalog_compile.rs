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
use xtask::content::{generate_collision, generate_gameplay_tags};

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
            .arg("--edition=2021")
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
    fs::write(
        &tags,
        format!("{TAG_HEADER}tag\tRureal.Fixture.Catalog\ntag\tRureal.Fixture.Added\n"),
    )
    .unwrap();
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
