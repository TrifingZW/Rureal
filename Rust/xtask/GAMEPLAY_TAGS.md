# Gameplay Tag snapshot (M5-04)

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

When validation resumes:

1. Run `cargo test -p xtask --test content` in the plugin Rust workspace.
2. Build the editor module and export a fixture with config, native, data-table, and implicit parent tags. Run the export twice and compare timestamps. Rename, add, and delete tags, then re-export and regenerate. Confirm a pair such as `Quest.First-Quest` and `Quest_First_Quest` fails Rust generation without replacing the output.
3. Compile a crate using the generated `GameplayTagId` constants, cook/package the project, and check `is_registered()` on those expected to be available in the target.

For a source-only fixture that captures a disposable project's configured tag, runs this generator twice, and records SHA-256 hashes for the snapshot and generated module, see [`Build/RurealContentCatalogFixture.md`](../../../../Build/RurealContentCatalogFixture.md). The fixture also captures the collision channels and profiles from the same project. It does not compile, cook, package, or verify runtime registration.
