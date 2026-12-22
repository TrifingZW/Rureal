# Content catalog fixture notes

This note describes the content-catalog generators, Rust host tests, and editor/cooked-probe source entry points that exist in this tree. It is not a pass report and contains no executed Unreal Engine 5.8 editor or packaged-Game evidence.

## Rust-side commands

From the plugin's `Rust/` workspace:

- `cargo test -p xtask --test content --test content_catalogs --test content_catalog_compile`
- `cargo xtask content <PrimaryAssets.tsv> <primary_assets.rs>`
- `cargo xtask content gameplay-tags <GameplayTags.tsv> <gameplay_tags.rs>`
- `cargo xtask content collision <Collision.tsv> <collision.rs>`
- `cargo xtask content string-tables <StringTables.tsv> <string_tables.rs>`
- `cargo xtask content catalogs <directory> <catalogs.rs>`

These commands only read exported snapshot files or a frozen snapshot directory and write Rust source; they do not launch Unreal.

## Rust-side sources and fixtures

- [`Rust/xtask/src/content.rs`](../../Rust/xtask/src/content.rs) and [`Rust/xtask/src/content_catalogs.rs`](../../Rust/xtask/src/content_catalogs.rs) implement snapshot parsing, Rust-name normalization and collision rejection, rendering, and unchanged-write skipping through `atomic::write_if_changed`.
- [`Rust/xtask/tests/content.rs`](../../Rust/xtask/tests/content.rs) builds temporary-directory fixtures for primary-asset and Gameplay Tag generation. It checks deterministic output, replacement of renamed or deleted entries, skipped writes for unchanged bytes, rejection of malformed or conflicting snapshots, and preservation of the previous output after a failed generation.
- [`Rust/xtask/tests/content_catalogs.rs`](../../Rust/xtask/tests/content_catalogs.rs) builds temporary-directory fixtures for String Table and collision generation. It checks distinct object and trace query spaces, slot validation, normalized-name conflicts, and failed-write preservation.
- [`Rust/xtask/tests/content_catalog_compile.rs`](../../Rust/xtask/tests/content_catalog_compile.rs) compiles generated modules with `rustc` as an external consumer, checks missing-symbol rejection, and compiles the phase consumer for baseline, add, rename, and delete fixtures.
- [`Rust/xtask/tests/content_catalog_consumer.rs`](../../Rust/xtask/tests/content_catalog_consumer.rs) is the standalone consumer compiled by the host test with `RUREAL_CATALOG_ROOT` and a phase `--cfg`. It emits the query plan from generated Rust constants and tests that retired symbols fail to compile in later phases.

See [`GAMEPLAY_TAGS.md`](../../Rust/xtask/GAMEPLAY_TAGS.md) and [`PRIMARY_ASSETS.md`](../../Rust/xtask/PRIMARY_ASSETS.md) for snapshot formats and `build.rs` usage.

## Editor and cooked-Game source entry points

- [`Source/RurealEditor/Private/Diagnostics/RsContentSnapshotTests.cpp`](../../Source/RurealEditor/Private/Diagnostics/RsContentSnapshotTests.cpp) defines editor automation tests `Rureal.ContentSnapshotPublish`, `Rureal.ContentSnapshotCatalogExport`, `Rureal.ContentSnapshotCollision`, `Rureal.ContentSnapshotGameplayTags`, `Rureal.ContentSnapshotStringTables`, `Rureal.ContentSnapshotPrimaryAssets`, and `Rureal.ContentSnapshotFixture`. It also registers the console command `rureal.CaptureSnapshotFixture <nonzero 32-hex-digit run ID> <baseline|rename|delete>` for disposable fixture content under `/Game/RurealSnapshotFixture/`, and reads `-RurealCatalogCapture=<32-hex-digit ID>` and `-RurealCatalogConflict=tag|channel|profile` for the catalog export and conflict checks.
- [`Source/Rureal/Private/Runtime/RsContentCatalogProbe.cpp`](../../Source/Rureal/Private/Runtime/RsContentCatalogProbe.cpp) defines the cooked Game subsystem probed with `-RurealContentCatalogProbe=<32-hex-digit ID>` and `-RurealCatalogPlan=<plan>`. It checks the plan against live Gameplay Tag and collision registries and writes a receipt under `Saved/Rureal/ContentCatalogProbe/`.

## Verification status and deferred Unreal run

Real UE 5.8 editor and packaged-Game fixture verification requires a real Unreal run: creating the disposable `/Game/RurealSnapshotFixture/` content, running the editor automation or `rureal.CaptureSnapshotFixture` baseline/rename/delete phases and catalog conflict cases with a fresh nonzero 32-hex-digit run ID, and cooking, packaging, and launching a Game target with the generated plan and probe arguments. No automated Win64 fixture runner script is included in the current tree, and no such UE run is included or claimed as executed evidence here. That verification remains deferred.

The Rust host suites run without Unreal and do not prove live editor registries, cook inclusion, or packaged-Game behavior. The editor and probe sources above are entry points for a future UE run, not evidence that the run occurred.
