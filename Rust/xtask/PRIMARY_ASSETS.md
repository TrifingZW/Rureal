# Primary asset snapshot (M5-04)

This is an opt-in generator for saved, registry-backed primary assets. It does not change the UHT reflection generator or the default stage/build workflow.

1. Save the project's assets, then run `rureal.ExportPrimaryAssetSnapshot` in the Unreal Editor console. The command uses the Asset Manager after its initial scan and publishes `Intermediate/Rureal/Content/PrimaryAssets.tsv` under the project root. Check the editor log for success before using the snapshot: a failed export leaves any previous snapshot in place. Re-export after content or scan settings change; restart the editor if the Asset Manager has not picked up those changes.
2. From the Rureal Rust workspace, run `cargo xtask content <path-to-PrimaryAssets.tsv> <path-to-primary_assets.rs>` to inspect the generated module, or use the same generator directly from the consuming crate's `build.rs`.

For `build.rs`, add a path build-dependency on the plugin's `Rust/xtask` crate. The example assumes `RUREAL_PRIMARY_ASSET_SNAPSHOT` points to the exported file, preferably using an absolute path:

```rust
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RUREAL_PRIMARY_ASSET_SNAPSHOT");
    let snapshot = PathBuf::from(env::var_os("RUREAL_PRIMARY_ASSET_SNAPSHOT")
        .expect("set RUREAL_PRIMARY_ASSET_SNAPSHOT to the exported PrimaryAssets.tsv"));
    println!("cargo:rerun-if-changed={}", snapshot.display());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("primary_assets.rs");
    xtask::content::generate_primary_assets(&snapshot, &output)
        .expect("generate primary asset bindings from snapshot");
}
```

Include the result at module scope with `include!(concat!(env!("OUT_DIR"), "/primary_assets.rs"));`. For example, a `Quest` type and `First-Quest` asset produce `primary_assets::type_quest::TYPE` and `primary_assets::type_quest::ASSET_FIRST_QUEST`. An asset constant carries the original type, name, and Unreal soft object path, including a Blueprint class suffix where supplied by the manager. No Unreal process is involved in this Cargo step.

The snapshot is UTF-8 without a BOM. Its first line is `rureal-primary-assets<TAB>1`; records are `type<TAB>type-name` or `asset<TAB>type-name<TAB>asset-name<TAB>top-level-object-path`. The file ends with LF. The generator rejects unknown or malformed records, missing type references, and duplicate Rust names after case folding and sanitization. Each successful generation replaces the entire module, so deleted entries are not kept. Both stages skip writes when their output bytes are unchanged.

The exporter excludes editor-only and dynamic primary asset types. It cannot recover duplicate IDs that Unreal has already collapsed to a single registration, and a present editor path does not guarantee that the asset is included in a target's cook. Keep using runtime Asset Manager lookups for discovery and loading. For asset-backed String Tables run `rureal.ExportStringTableSnapshot` and `cargo xtask content string-tables <StringTables.tsv> <string_tables.rs>`, or use `generate_string_tables`. Keep `PrimaryAssets.tsv` and `StringTables.tsv` from the same successful asset capture. Their Map/table phase receipts and packaged loading checks are separate from the [Gameplay Tag and collision catalogs](GAMEPLAY_TAGS.md) and [content catalog fixture notes](../../Build/Scripts/RurealContentCatalogFixture.md); live UE fixture verification for either chain is deferred, and a pass in one chain does not imply a pass in the other.
