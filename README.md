English | [简体中文](README.zh-CN.md)

<!-- PROJECT LOGO -->
<br />
<div align="center">
  <a href="https://github.com/TrifingZW/Rureal">
    <img src="Resources/Icon.png" alt="Logo" width="128" height="128">
  </a>

  <h1 align="center">Rureal</h1>
</div>

# About

Rureal is a Rust scripting solution for Unreal Engine 5. It aims to put Rust between C++ and Blueprints without reaching into the engine's internals: it keeps the capabilities of the engine's reflection, Blueprint, and asset systems, while offering a development experience close to the modern Rust ecosystem.

## Philosophy

Rureal uses [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp) (a C# scripting solution for Unreal) as its capability baseline, and [gdext](https://github.com/godot-rust/gdext) (Rust bindings for Godot) as its reference for API ergonomics. It does not try to reproduce an existing implementation line by line; instead it translates the mature capabilities of a managed runtime into native mechanisms that fit Rust's ownership model.

## Features

Rureal organizes its capabilities around script types.

The [project roadmap (Chinese)](Docs/Roadmap.zh-CN.md) is the sole source for current progress and scheduling.

- **Script types**: Script classes can derive from engine classes, and Blueprints can in turn derive from script classes. Direct Rust-to-Rust derivation has [additional requirements](#limitations). A script class can declare properties, functions, default components, component overrides, replication rules, remote calls, and lifecycle behavior; designers can adjust defaults and component configuration at the Blueprint level.
- **Reflection contracts**: Script structs, enums, interfaces, and delegates are supported. Structs can be used for field-level synchronization and by-value calls; enums can appear in properties and function signatures; interfaces and delegates express contracts between Blueprints and Rust. Types generate descriptors at compile time and register with the engine's reflection system when the module loads.
- **Engine calls**: Engine functions can be invoked through reflection. Arguments are marshaled through a parameter frame, where objects, strings, containers, structs, and primitive values are read and written along their own safe paths; results and output parameters are written back into Rust values. Function layouts are resolved on demand; scripts do not need to bind specific engine symbols at compile time.
- **Value model**: Common containers, optional values, object references, class references, soft references, weak references, and lazy references are supported. Object references distinguish owning from non-owning semantics; soft references can be resolved by path; containers and optional values share a unified path-access model.
- **Scheduling and lifecycle**: Async actions, delays, timers, static variables, and game-thread scheduling are supported. Async loading goes through the engine's streaming system, and world cleanup and module unload reclaim the associated callbacks and payloads, avoiding dangling state across dynamic library boundaries. Queued and running script tasks are tracked; module unload rejects new tasks, destroys queued payloads, and waits for running background work before releasing the library.
- **Editor integration**: Script classes participate in Blueprint compilation, assets can open their corresponding script source, types and modules can be created through wizards, hot reload can rebuild and load script modules, and diagnostic commands can dump script types and host bindings.
- **Build toolchain**: Engine reflection metadata export, Rust binding generation, script module build and deployment, and runtime tier selection by target type and build configuration. Optional editor snapshots can also generate Rust identifiers for primary assets, Gameplay Tags, asset-backed String Tables, and collision channels and profiles. Cargo consumes the snapshots without launching Unreal; identifiers describe snapshot presence and do not guarantee that arbitrary content is present in a cooked build. Keep generated output out of source control.
- **Validation** covers Rust unit tests, macro and type-system tests, editor automation, Blueprint and PIE smoke tests, and call-stack benchmarks. The read-only release contract check and three-round review verify declarations, tracked outputs and frozen evidence. Target certification is separate. Results apply only to the revision, targets and cases tested. The [type-safety benchmarks](Docs/Type-Safety-Benchmarks.zh-CN.md) document historical measurements.

## Behavior

1. **Build phase**: UBT/UHT runs the `RurealGlue` exporter to write per-module reflection snapshots. When `<Project>/Rust/` contains script modules, the plugin's post-build step discovers every module, uses those snapshots to generate bindings, and builds and stages each module's library and manifest for the Unreal target. Each module is an independent crate directory (it may be a standalone package or participate in its own workspace). External script crates can be staged explicitly after export.
2. **Load phase**: The host selects `<module>.<Configuration>.<TargetType>.RurealLoad.json` files in the target runtime directory. Normal loading requires deployment schema 2 and matching module, target name/type, configuration, platform, architecture, Rust triple and profile. A complete `RurealLoadOrder.json` can order the selected modules; otherwise the host orders them by dependencies, then priority/name within each ready group. Modules register enums, structs, delegates, interfaces and script classes at entry. Struct registration retries dependencies; queued classes are compiled parent first after engine initialization. `Saved/Rureal/Startup.txt` records pending and failed class counts, not successful instance attachment.
3. **Runtime phase**: Script calls enter Rust instances through objects. Script properties are synchronized before and after calls as needed; engine functions execute through reflected parameter frames, with output parameters and return values written back. Script panics are caught at the dynamic library boundary and reported; they never propagate into the engine call stack. Object destruction, world cleanup, and module unload reclaim instances, references, timers, delayed tasks, and async payloads at their respective boundaries.
4. **Editor phase**: Script classes participate in Blueprint compilation and parent-class resolution; asset actions, source navigation, type and module wizards, and plugin templates connect script development to existing editor workflows. Hot reload is triggered explicitly from the editor and rebuilds and loads modules; if PIE is active or live script instances exist, the request is refused with diagnostics listing the blockers, so Rust state from the old dynamic library is never migrated into the new one.
5. **Scheduling**: Script execution stays on the game thread; async loading, timers, and delayed tasks are scheduled back to the game thread by the host. Object references are expressed as index-plus-serial, and weak references validate the serial when resolved; instance storage uses an occupancy count so active access during destruction can complete safely.

## Layout

Once installed, Rureal occupies both its own plugin directory and project-level script, build, and cache directories.

```text
<Project>/
├─ Plugins/Rureal/         The plugin itself
├─ Rust/                   Project-level Rust script modules (one crate per module)
├─ Binaries/Rust/          Script libraries and load manifests by platform and architecture
├─ Intermediate/Rureal/    Reflection snapshots, generated C++ glue and optional content snapshots
└─ Saved/                  Logs, caches, and benchmark output
```

Each module is an independent crate directory at `<Project>/Rust/<Module>/Cargo.toml`; discovery uses the crate's `[package] name` as the runtime module name. Use kebab-case names and directories such as `my-module` (Cargo normalizes the Rust crate identifier and dynamic library stem to `my_module`; existing underscore names remain supported). A module may be a standalone package, belong to an optional workspace, or declare `[package.metadata.rureal]` fields for runtime `dependencies`, `unloadable` and `priority`. Manifest entries staged from discovery are marked project-managed: a full project stage (`--all` or the default) removes manifests, unreferenced libraries and receipt entries for project-managed modules that are no longer discoverable under `<Project>/Rust/`, while standalone or plugin crates staged with `--manifest` and other target identities are preserved.

The generated target bindings workspace is recorded at `<Project>/Intermediate/Rureal/Bindings/` with `RurealBindings.json`, which stores the full target identity, snapshot hash, ABI fingerprint and the SHA-256 manifest of every managed file including `bindings/src/abi.rs`. Migrated script manifests depend on the facade explicitly with `ue = { package = "rureal-bindings", path = "../../Intermediate/Rureal/Bindings/bindings" }` and use `#[entry(bindings = ue)]`; `stage` verifies the prepared workspace manifest, target identity and expected ABI fingerprint before deployment. Old manifests that still point at the plugin `rureal-engine` crate need an explicit dependency migration; adding `pub use` re-exports alone cannot repair a Cargo path. `cargo xtask migrate` is a read-only migration check and `--diff` prints reviewable differences without rewriting user files. The facade re-exports version constants, `ue::fastpath` (`ActorHandle` and actor read functions), and modules; types are accessed through canonical `ue::<module>::<Type>` paths. P6 removed transitional root aliases after verifying no production, template, fixture or example dependencies remained; `RurealBindings.json` still records root-name conflicts (`rootAliases.conflicts`) and migration paths rather than guessing. The default and only supported build chain generates and validates the target workspace and writes the C++ glue; P6 removed `cargo xtask generate --legacy`, the single-file `generated.rs` renderer, the `OUT_DIR/generated.rs` import and the `target/rureal/generated.rs` inspection copy. No-argument `#[entry]` defaults to the `ue` facade.

Inside the plugin, responsibilities are split as follows:

- Host and runtime: object lifecycle, reflection registration, argument marshaling, module loading.
- Bindings and extensions: object references, containers, strings, math types, and wrappers for engine capabilities.
- Editor integration: Blueprint compilation, asset actions, source navigation, hot reload, wizards, and diagnostics.
- Rust workspace: runtime core, procedural macros, code generators, engine bindings, and build tooling.
- Templates and resources: plugin templates, icons, and plugin content.
- Build automation: script sources for the Unreal build and packaging pipeline.

Build automation sources are part of the plugin sources; their compiled output and intermediate records are generated artifacts. Generated artifacts should not enter source control and can be regenerated by a standard build after being cleaned. The release contract and review readers under `Build/Scripts/` read source and evidence only; they do not build, deploy or certify a target.

## ABI and reflection snapshot migration

| Contract | Current | Applies to |
|---|---|---|
| `host-abi` | `6` | Host table and DLL handshake |
| `class-abi` | `24` | Script class descriptor |
| `type-abi` | `9` | Enum, struct, interface and delegate descriptors |
| `reflection-schema` | `5` | UHT JSON `schemaVersion` |
| `reflection-ir` | `4` | Separate, required `irVersion` in every shard |

**Bindings workspace contract.** The target workspace records its complete identity, snapshot hash (`snapshotHash`), ABI fingerprint (`abiFingerprint`) and managed file digests in `RurealBindings.json`; `bindings/src/abi.rs` carries the version constants and NUL-terminated fingerprint bytes, and the script entry macro exports `rureal_generated_abi_fingerprint` once per cdylib while `ue::fastpath` provides the facade re-exports for `ActorHandle` and actor read functions. Deployment and automation checks verify the workspace file manifest, target identity and `bindings/src/abi.rs` before staging; `rootAliases.conflicts` records root-name conflict diagnostics and migration paths in the index, while root-level type aliases were removed in P6.

**Generated C++ glue and ABI fingerprint.** `rureal-codegen` writes module glue to `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl` and a target aggregate to `Intermediate/Rureal/Generated/<Target>/RurealGeneratedGlue.inl` (nonstandard reflection directories use `<reflectionDir>/Generated/`; path components outside `[A-Za-z0-9_-]` are `%XX`-encoded). Fixed `Source/Rureal/Private/RsGeneratedGlue.cpp` and `Source/Rureal/Public/Interop/RsGeneratedGlue.h` include the aggregate when present and expose `Rureal::Generated::HasGeneratedGlue()` / `GetGeneratedAbiFingerprint()`. Generated Rust bindings embed `RUREAL_ABI_FINGERPRINT` plus codegen, schema, IR, host-ABI and descriptor-ABI version constants, and export `rureal_generated_abi_fingerprint` (a NUL-terminated static `sha256:` string); C++ glue defines `RurealGeneratedAbiFingerprint`, module/aggregate version constants and compile-time `static_assert` checks against `RUREAL_EXPECTED_ABI_FINGERPRINT`, `RUREAL_EXPECTED_HOST_ABI_VERSION`, `RUREAL_EXPECTED_CLASS_ABI_VERSION` and `RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION` when supplied. The fingerprint is a `sha256:` digest over canonical schema/IR versions, engine identity, types and layout proofs, external declarations, capability manifest, host/type ABI and codegen version; a mismatched snapshot `abiFingerprint` is rejected with `abi_fingerprint_mismatch`, and an unsupported schema/IR version (including schema v2 / IR v1) is rejected with `incompatible_version`; no legacy conversion fallback remains. At module load the host first checks `rureal_abi_version` (ABI 6), then compares the module export with `Rureal::Generated::GetGeneratedAbiFingerprint()` whenever the host has generated glue; missing/empty exports or mismatches reject the library before entry, while a host without generated glue logs the legacy path. Descriptor registration checks descriptor ABI/size, and typed handle registration uses `FRsHandleRegistry` with reflection epochs.

**Upgrade the host, exporter and all script crates together.** `ABI mismatch` or `descriptor ABI/size mismatch` means rebuild and restage, not rename a DLL. `incompatible reflection snapshot` means re-export with this revision of `RurealGlue`: schema v1 and v2 without the current IR are not production inputs. Never patch the numbers. Deployment schema, binding key versions and capability bits are separate contracts.

Retained transition entries are listed in the [ABI contract's release checklist (Chinese)](Docs/Abi-Contract.zh-CN.md#发布检查) with a stable key, current status, deadline, required evidence and sole replacement entry. No transition entries remain: the completed `ir-legacy-schema-v2`, `core-legacy-conversion-api`, `objectptr-raw`, `path-hot-path` and `bind-rsscript-per-kind-exports` entries are no longer listed, and the precheck rejects re-introducing any retired transition row or legacy per-kind binding. They do not form a second version source.

1. **Stop and preserve.** Close Editor, game, watch/hot reload and build workers. Back up sources, Cargo manifests/locks, assets, configuration and rollback sets. Record each target, platform, architecture, configuration, features, module dependencies and unload policy **before** staging: `stage` can inherit metadata and retire the old unqualified `<module>.RurealLoad.json`.
2. **Isolate obsolete output.** Prefer a fresh checkout and separate Cargo target directory. Otherwise set aside only owned outputs outside the build/load paths: project `Intermediate/Rureal/Reflection/` shards (`*.rureal.json`) and associated `RurealSchema.json` if present, affected UE host/exporter intermediates and receipts, and this target's managed files under `Intermediate/Rureal/Bindings/`. Check `RUREAL_REFLECTION_DIR` and `CARGO_TARGET_DIR` overrides. (The legacy `OUT_DIR/generated.rs` bindings and `target/rureal/generated.rs` inspection copy were removed in P6 and are no longer produced.) Isolate stale manifests, order file and libraries under `Binaries/Rust/<Platform>/` **as a set** with affected receipts; never wipe a shared directory. Preserve other targets, user files and referenced libraries.
3. **Rebuild one UE target at a time.** Rebuild the plugin and target with UBT/UHT, forcing a fresh export before Cargo consumes it. Finish staging before switching targets sharing a directory, or use isolated workspaces. `stage` honors an explicit `RUREAL_REFLECTION_DIR` first. Otherwise, if `Reflection/Targets/` exists, it requires this target's `RurealSchema.json` there, not loose shards from the shared root. For example, rebuild `MyGameEditor` / Editor / Development first, then `MyGame` / Game separately for Development and Shipping. Never ship Editor shards or binaries. Re-export optional content snapshots separately if used.
4. **Generate, build and deploy.** With `<Project>/Rust/` containing script modules, the plugin post-build step invokes `cargo xtask stage --all` to discover and stage every module (`--module <name>` or `--package <name>` selects a subset). UHT invokes `cargo xtask generate` to generate and validate the target bindings workspace under `Intermediate/Rureal/Bindings/` and write the C++ glue; there is no single-file `generated.rs` or `OUT_DIR` generation path. For a separate crate not staged by that step, run the following **from the plugin's `Rust/` directory** after export. Replace the paths and all target arguments with the actual build identity:

   ```text
   cargo xtask stage --project "D:/Projects/MyGame" --manifest "D:/Projects/MyGame/Plugins/MyScripts/Rust/MyScripts/Cargo.toml" --versioned --target MyGameEditor --target-type Editor --configuration Development --platform Win64 --architecture x64
   ```

   The UE 5.8 post-build step passes `--ubt-metadata`; for manual staging specify the actual architecture, not the build machine's. Any `--target-triple` must agree. Restore `--features`, repeated `--dependency` and `--not-unloadable`/`--unloadable` as applicable. If using `--load-order`, request it on the last stage for this identity; `RurealLoadOrder.json` is shared within the runtime directory.
5. **Check before reclaiming.** Match the `<module>.<Configuration>.<TargetType>.RurealLoad.json` identity, snapshot and library hashes, dependencies and library path against the actual output, `.target` and `TargetMetadata.json`. For Game, Cook/Package again. Cold-start each target, check actual module loads and registrations in the log and `Saved/Rureal/Startup.txt`. Only retire superseded versions after all manifests, order files, receipts, staged packages and rollback sets no longer need them. On failure restore a complete matching set, not a single library.

**Restage for each target.** A valid legacy manifest can supply migration settings to `stage`, not a runtime fallback. For an old, incomplete or foreign identity, isolate the affected set and rerun `stage --versioned` with the actual target and its dependencies. Do not rename or copy another target's manifest or reuse its load order. Targets with the same configuration/type suffix but different names need separate deployments.

Under `Binaries/Rust/`, x64 uses `Win64/`, `Mac/` or `Linux/`. ARM64 uses `Win64/arm64/`, `Mac/arm64/` or the separate UE platform `LinuxArm64/`. Build one architecture per invocation. These are [staging paths](Build/Scripts/Win64ReleasePipelineEvidence.md), not additional certified targets.

From the plugin root, `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` is a read-only source and Git index check, **not** release certification. A successful run prints one `Release declarations:` line and a `Source/index precheck only` notice; any mismatch or missing input aborts. See the [release checklist (Chinese)](Docs/Abi-Contract.zh-CN.md#发布检查) and [Win64 evidence pipeline](Build/Scripts/Win64ReleasePipelineEvidence.md).

Release review is a separate, evidence-only step. [`Test-RurealReleaseReview.ps1`](Build/Scripts/Test-RurealReleaseReview.ps1) links three independent rounds from one frozen M5-05 pipeline directory: UHT or macro declarations to generated code and host marshaling, real UE behavior failures to diagnostics and rollback, and a clean build to target snapshots, ABI/descriptor definitions, Cargo artifacts and packaging manifests. It also requires an expected-only worktree (expected and observed path sets equal), a hashed destination for every cross-reference difference across all three rounds, and removal evidence for retired paths and temporary switches. The reader opens files only; it does not launch Unreal, run Cargo, clean directories or execute commands recorded in a report. The synthetic fixtures and the exact `release-review.json` layout are described in the [alignment snapshot](Docs/Interop-Alignment.zh-CN.md). A linked review is not a G3 or release pass, does not promote a target to `Passed`, and does not update roadmap checkboxes.

## Limitations

Rureal is still growing and should not currently be described as a complete replacement for UnrealSharp or C++.

- **Types and calls**: Generated bindings include native instance and static calls, enums/flags, property accessors, verified structs, common containers and typed single-, multicast and sparse delegates. Selected flat array/map/set inputs and single-cast outputs and returns have source paths; the generated delegate container paths covered here restrict map keys and set elements to supported integers. Scalar/string InOut and object/class/interface arguments remain signature-dependent. Ordinary script functions can return single values, arrays, maps and sets; optional containers still use out parameters. `FText` retains namespace, key and source alongside display text. Unsupported members are isolated with reason codes, including unsupported delegate elements, floating-point map keys, nested container frames and Optional/Weak/Lazy forward-call slots.
- **Script inheritance**: New `#[uclass]` shards set `DeclaredInstanceState` (`1 << 1`). Older shards without it can stand alone under the same ABI, but cannot be a Rust parent or child. Rebuild both modules. Each layer needs paired create/destroy callbacks and a direct, registered Rust base where applicable. A Blueprint may derive from the chain, not sit between Rust layers. Do not shadow fields or methods or override RPCs; only eligible events with matching signatures can be overridden.
- **Attachment and parent calls**: For one live UObject ID, the host creates separate Rust values from base to leaf and publishes the attachment only after all layers succeed. Cleanup runs in reverse. Methods borrow their declaring layer. During an instance dispatch, `invoke_parent` searches above that declaration on the same receiver. It takes no argument frame or return slot and targets a Rust instance method or a reflected native Blueprint event, not an arbitrary C++ virtual.
- **RPCs**: Use the generated `T::rpc_<method>(&target, ...) -> bool` sender for a script Server, Client or NetMulticast method. Calling the Rust body directly does not send. Supported inputs include scalars, strings/names, enums, checked object/class/interface references and selected flat `RsArray` values. No mutable inputs, out parameters or synchronous returns. `InvokeRpc` uses `ProcessEvent` callspace; `true` means host dispatch, not remote delivery or validation. Forwarded UE RPCs still require an eligible native signature; use a separate response RPC for results.
- **Custom replication**: Only a direct child of the native `/Script/Rureal.RsReplicationActor` may declare `custom_replication`. Implement a side-effect-free `fn custom_replication_state(&self) -> u32`. Bits 0–31 follow only `#[uproperty(replicated, lifetime = "Custom")]` fields in declaration order, per instance, not per connection. The native `URurealReplicatedObject` base exposes `DestroyObject`, `DestroyOnRemotePeers` and `TearOffOnRemotePeers`; the remote variants require authority and a registered subobject, and remove the local registration. See the [replication fixture](Build/Scripts/Win64ReplicationFixture.zh-CN.md).
- **Special thunks**: Raw `CustomThunk` and wildcard nodes stay out of ordinary frames. Use the seven concrete `RsTypedThunkLibrary` entries: `ArrayAddInt`, `ArrayAddUniqueInt`, `ArrayAddUniqueString`, `ArrayFindInt`, `ArrayRemoveItemInt`, `MapFindIntString` and `SetContainsInt`. They do not infer arbitrary pin types or rewrite the original calls.
- **FieldNotify**: Dynamic classes still cannot declare `INotifyFieldValueChanged` or mark a generated property `FieldNotify`. Subscribe to a separate `URsFieldNotifyAdapter` bound to one writable, Blueprint-visible, non-replicated script field (`int32`, `int64`, `bool`, `FString` or `FName`). Only `int32` also permits a matching script getter/setter pair. Adapter writes notify on a confirmed change; unrelated writes are not intercepted.
- **Struct layout**: Struct mirroring only covers verified fixed-size value types. Structs containing references, containers, bitfields, or hidden layout are not mirrored byte-for-byte, to avoid memory misalignment; script struct fields use the exact integer path instead of an `f64` round trip. Some common engine capabilities still require a hand-written adapter.
- **Hot reload**: There is no managed-runtime-level in-place patching. When PIE is active or live script instances exist, reload is refused with diagnostics listing the blockers; modules marked non-unloadable block reload, and background tasks must drain before a module can be released. This is a safety tradeoff, not a complete instant hot update.
- **Platform support** is limited to Windows x64. Mac, Linux, LinuxArm64 and Arm64 are `OutOfScope`. Editor Shipping is `Unsupported` by the engine. Win64 Client and Server are `Unsupported` by the installed engine distribution. Editor Cook and Package are `NotApplicable`. Historical Win64 evidence for UE 5.8 covers Editor Development, Game Development and Game Shipping.
- **Modules and packaging**: Declare runtime dependencies in load manifests; the host orders them. Cargo dependencies are not a deployment plan. The prior Game fixture covered build, Cook, Package and packaged cold start. Collect fresh evidence for each release; Editor packaging is `NotApplicable` because Editor is not a packaged target.
- **Frame reuse**: Off by default. Set `RUREAL_FRAME_REUSE=1` before startup to opt into bounded layout/plan caching and eligible small-frame storage reuse. Frame IDs are never reused. A cache hit does not establish a speedup; see the [measurement guide](Build/Scripts/MeasureBenchmark.zh-CN.md).
- **Actor reads**: Generated calls do not select fast paths by name. `fastpath::read_actor` takes a serial-bearing ID and defaults to `Reflected`. Optional UE 5.8 direct v2 keys cover only location, rotation, scale and velocity. `DirectOnly` never falls back; `PreferDirect` may use equivalent checked reflection only for a missing direct key or inapplicability before dispatch. Never retry failures or generation changes. Old ABI 6 pointer keys are for existing DLLs only: an address cannot prove it was not reused.
- **Version coupling**: Rureal is coupled to engine versions, reflection metadata, and dynamic library ABI. Upgrading the engine or changing build configuration requires regenerating reflection and bindings and re-validating script modules.
- **Tooling**: Diagnostics, code generation tests, and editor feedback are still being filled in. Current capabilities suit validating direction, building prototypes, and controlled projects; they should not be read as covering every boundary of a mature product.

## Origins and Acknowledgments

Rureal's capability boundaries come from [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp). It offers a mature C# solution as a reference: how to expose engine types through reflection, how to organize script classes and user types, and how to chain compilation, generation, editor integration, and packaging into a single engineering pipeline. Rureal studies these domain models and implements the corresponding capabilities independently, in Rust style, rather than copying its managed runtime.

Rureal's API ergonomics come from [gdext](https://github.com/godot-rust/gdext). It shows how Rust bindings can respect ownership, borrowing, and error boundaries, and how engine objects, containers, and value types can be carried by idiomatic Rust expressions. Rureal borrows from these design tradeoffs without translating object-oriented C# habits directly into Rust.

Rureal itself is dual-licensed under MIT or Apache-2.0. UnrealSharp is licensed under MIT and gdext under MPL-2.0. Rureal currently only references their published domain models, API designs, and engineering tradeoffs, and contains no source code from either project; if their source is introduced or modified in the future, the relevant files will retain their original licenses and copyright notices, and third-party notices will be listed separately.

> [!IMPORTANT]
>
> Thanks to the maintainers and contributors of UnrealSharp and gdext, to the Unreal Engine and Rust communities, and to everyone who has raised issues, submitted code, or shared experience. Every gift from the open-source community is what keeps this project moving.

## Contributing

Improvements are welcome. Feature suggestions, issue reports, and code changes can all be raised through Issues or Pull Requests; please read the repository's [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) before participating.

1. Fork this repository
2. Create a feature branch (`git checkout -b feature/your-feature`)
3. Commit your changes (`git commit -m 'Add your feature'`)
4. Push the branch (`git push origin feature/your-feature`)
5. Open a Pull Request

If you only want to make a suggestion, you can also open an Issue with the `enhancement` label.

### Contributors

<a href="https://github.com/TrifingZW/Rureal/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=TrifingZW/Rureal" alt="Contributors" />
</a>

## License

This project is dual-licensed under MIT or Apache-2.0. [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE) in the repository root contain the respective license texts; the workspace declaration in `Rust/Cargo.toml` is `MIT OR Apache-2.0`.

## Contact

Maintainer: TrifingZW

- Email: <TrifingZW@gmail.com>
- Repository: [https://github.com/TrifingZW/Rureal](https://github.com/TrifingZW/Rureal)
- Feedback: please use the repository's Issues
