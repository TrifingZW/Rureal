# Gameplay Tag and collision snapshots (M5-04)

1. After loading the relevant tag sources in the Unreal Editor, run `rureal.ExportGameplayTagSnapshot` in the console. Check the editor log for success; a failed export leaves any previous snapshot in place. The command waits for startup native tag registration and exports the manager's current tag tree, including implicit parents and tags loaded from configuration, data tables, and native code. Redirect aliases are not exported as separate entries. Re-export after changing tag sources and refreshing the tag tree.
2. From the plugin's Rust workspace, run `cargo xtask content gameplay-tags <path-to-GameplayTags.tsv> <path-to-gameplay_tags.rs>`. The snapshot is at `Intermediate/Rureal/Content/GameplayTags.tsv` under the project root. No Unreal process is involved in this Cargo step.

For `build.rs`, add a path build-dependency on the plugin's `Rust/xtask` crate and set `RUREAL_GAMEPLAY_TAG_SNAPSHOT` to the exported snapshot, preferably using an absolute path:

```rust
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RUREAL_GAMEPLAY_TAG_SNAPSHOT");
    let snapshot = PathBuf::from(env::var_os("RUREAL_GAMEPLAY_TAG_SNAPSHOT")
        .expect("set RUREAL_GAMEPLAY_TAG_SNAPSHOT to the exported GameplayTags.tsv"));
    println!("cargo:rerun-if-changed={}", snapshot.display());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("gameplay_tags.rs");
    xtask::content::generate_gameplay_tags(&snapshot, &output)
        .expect("generate Gameplay Tag IDs from snapshot");
}
```

Include the result at module scope with `include!(concat!(env!("OUT_DIR"), "/gameplay_tags.rs"));`. `Quest.First-Quest` becomes `gameplay_tags::TAG_QUEST_FIRST_QUEST`, a `GameplayTagId` constant that preserves the full name. To use it with Rureal's runtime wrapper, write `rureal::GameplayTag::new(gameplay_tags::TAG_QUEST_FIRST_QUEST.as_str())`. This constructs a value, not a registration. Use `is_registered()` when runtime availability matters: an editor snapshot can contain tags absent from a cooked target and cannot include tags registered later.

The snapshot is UTF-8 without a BOM, with header `rureal-gameplay-tags<TAB>1` and one `tag<TAB>full-tag-name` record per tag. It ends with LF. The generator validates the record structure; the exporter also validates names against the editor's tag settings. Constants use `TAG_` plus ASCII uppercase letters and digits, with all other characters replaced by `_`. Name collisions (including duplicates and case-only differences) fail generation with a line number and both names. Generation replaces the whole module so removed tags do not leave stale constants. Both steps skip writes when the output is unchanged.

## Collision and joint publication

Run `rureal.ExportCollisionSnapshot` after reloading the project's collision settings. The editor exports `Intermediate/Rureal/Content/Collision.tsv` with header `rureal-collision<TAB>1` and records `channel<TAB>name<TAB>slot<TAB>object|trace<TAB>query` or `profile<TAB>name`. Only query-mapped channels are included. Channel slots and zero-based query indices are distinct, and object/trace query spaces are independent. Names are not Rust enum ordinals. A `CollisionProfileId` carries the name, not an embedded copy of the profile's responses.

- `cargo xtask content collision <Collision.tsv> <collision.rs>` emits `collision::CHANNEL_<NAME>` (`CollisionChannel { name, channel, query }`, with `CollisionQuery::Object(u8)` or `::Trace(u8)`) and `collision::PROFILE_<NAME>` (`CollisionProfileId`, access the name via `.0`). `generate_collision` is the single-file build-script entry point.
- `cargo xtask content catalogs <directory> <catalogs.rs>` validates **both** `GameplayTags.tsv` and `Collision.tsv` before publishing a single include file. This does not launch UE, refresh a registry, or make two independent editor exports transactional. Only pass a frozen directory from the same successful capture. Never include the joint file and the individual modules at the same scope.
- `render_gameplay_tags` and `render_collision` accept already-read snapshot text. A failure does not authorize falling back to stale output. Each exporter now rejects a normalized Rust name collision **before** replacing its own snapshot. A conflict in either input also prevents joint Rust publication. UE registrations already merged by the engine are not recoverable here.

Example `build.rs` for joint consumers (use a path build-dependency on `Rust/xtask`):

```rust
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RUREAL_CATALOG_SNAPSHOTS");
    let dir = PathBuf::from(env::var_os("RUREAL_CATALOG_SNAPSHOTS").expect("capture directory"));
    for name in ["GameplayTags.tsv", "Collision.tsv"] {
        println!("cargo:rerun-if-changed={}", dir.join(name).display());
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("catalogs.rs");
    xtask::content::generate_catalogs(&dir, &output).expect("valid, complete catalog capture");
}
```

Use `include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));`. Regenerate for the settings used by the intended Cook. A channel rename can reuse a slot; deletion can change query indices of surviving names.

## Reproducible fixture (source, not a pass report)

From the plugin Rust workspace the host suites are `cargo test -p xtask --test content --test content_catalogs --test content_catalog_compile`. They use temporary-directory fixtures to check deterministic rendering, unchanged writes, replacement of renamed and deleted entries, rejected conflicts without overwriting, paired publication, and compilation of a [typed consumer](tests/content_catalog_consumer.rs). See the [content catalog fixture notes](../../Build/Scripts/RurealContentCatalogFixture.md) for the Rust-side commands and the editor and cooked-probe source entry points. Real UE 5.8 editor and packaged-Game fixture verification requires a real UE run with disposable fixture content; no Win64 fixture runner or executed UE result is included here, so that verification remains deferred. It would test configured tags and implicit parents, not all native and data-table tag sources or a packaged Rust module.
