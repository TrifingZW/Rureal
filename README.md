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

- **Script types**: Script classes can derive from engine classes, and Blueprints can in turn derive from script classes. A script class can declare properties, functions, default components, component overrides, replication rules, remote calls, and lifecycle behavior; designers can adjust defaults and component configuration at the Blueprint level.
- **Reflection contracts**: Script structs, enums, interfaces, and delegates are supported. Structs can be used for field-level synchronization and by-value calls; enums can appear in properties and function signatures; interfaces and delegates express contracts between Blueprints and Rust. Types generate descriptors at compile time and register with the engine's reflection system when the module loads.
- **Engine calls**: Engine functions can be invoked through reflection. Arguments are marshaled through a parameter frame, where objects, strings, containers, structs, and primitive values are read and written along their own safe paths; results and output parameters are written back into Rust values. Function layouts are resolved on demand and cached, so scripts do not need to bind specific engine symbols at compile time.
- **Value model**: Common containers, optional values, object references, class references, soft references, weak references, and lazy references are supported. Object references distinguish owning from non-owning semantics; soft references can be resolved by path; containers and optional values share a unified path-access model.
- **Scheduling and lifecycle**: Async actions, delays, timers, static variables, and game-thread scheduling are supported. Async loading goes through the engine's streaming system, and world cleanup and module unload reclaim the associated callbacks and payloads, avoiding dangling state across dynamic library boundaries. Queued and running script tasks are tracked; module unload rejects new tasks, destroys queued payloads, and waits for running background work before releasing the library.
- **Editor integration**: Script classes participate in Blueprint compilation, assets can open their corresponding script source, types and projects can be created through wizards, hot reload can rebuild and load script modules, and diagnostic commands can dump script types and host bindings.
- **Build toolchain**: Engine reflection metadata export, Rust binding generation, script module build and deployment, and runtime tier selection by target type and build configuration. Optional editor snapshots can also generate Rust identifiers for primary assets, Gameplay Tags, asset-backed String Tables, and collision channels and profiles. Cargo consumes the snapshots without launching Unreal; identifiers describe snapshot presence and do not guarantee that arbitrary content is present in a cooked build. On Win64 / UE 5.8, the Game Development and Shipping configurations have been built, cooked, packaged, and cold-started; generated output does not enter source control.
- **Validation**: Rust unit tests, macro and type-system tests, editor automation, Blueprint and PIE smoke tests, and call-stack benchmarks. The current Win64 / UE 5.8 editor audit runs 144 automation tests. Coverage is still expanding; current results only describe what has actually been tested.

## Behavior

1. **Build phase**: UBT/UHT runs the `RurealGlue` exporter to write per-module reflection snapshots. When `<Project>/Rust/Cargo.toml` exists, the plugin's post-build step uses those snapshots to generate bindings, build the project script module, and stage its library and manifest for the Unreal target. External script crates can be staged explicitly after export.
2. **Load phase**: The host scans module descriptions in the runtime directory, prefers a complete `RurealLoadOrder.json`, and otherwise loads dynamic libraries in dependency order, using priority/name order within each dependency wave. Deployment manifests are named per build identity (`<module>.<Configuration>.<TargetType>.RurealLoad.json`) so Editor and packaged targets can coexist; the host selects the manifest matching the running executable. Each module registers its enums, structs, delegates, interfaces, and script classes at its entry point; structs are registered with dependency-aware retries, and script classes are compiled and attached after engine initialization. Registration failures are reported with clear diagnostics instead of silently crashing the host, and a startup summary is written to `Saved/Rureal/Startup.txt` with pending and failed script-class counts.
3. **Runtime phase**: Script calls enter Rust instances through objects. Script properties are synchronized before and after calls as needed; engine functions execute through reflected parameter frames, with output parameters and return values written back. Script panics are caught at the dynamic library boundary and reported; they never propagate into the engine call stack. Object destruction, world cleanup, and module unload reclaim instances, references, timers, delayed tasks, and async payloads at their respective boundaries.
4. **Editor phase**: Script classes participate in Blueprint compilation and parent-class resolution; asset actions, source navigation, type wizards, and project templates connect script development to existing editor workflows. Hot reload rebuilds and loads modules; when live script instances exist, the request is queued until those instances are destroyed, so Rust state from the old dynamic library is never migrated into the new one.
5. **Scheduling**: Script execution stays on the game thread; async loading, timers, and delayed tasks are scheduled back to the game thread by the host. Object references are expressed as index-plus-serial, and weak references validate the serial when resolved; instance storage uses an occupancy count so active access during destruction can complete safely.

## Layout

Once installed, Rureal occupies both its own plugin directory and project-level script, build, and cache directories.

```text
<Project>/
├─ Plugins/Rureal/         The plugin itself
├─ Rust/                   Project-level Rust script modules
├─ Binaries/Rust/          Deployed script dynamic libraries and load descriptors, per platform
├─ Intermediate/Rureal/    Reflection descriptions, generated bindings, and build intermediates
└─ Saved/                  Logs, caches, and benchmark output
```

Inside the plugin, responsibilities are split as follows:

- Host and runtime: object lifecycle, reflection registration, argument marshaling, module loading.
- Bindings and extensions: object references, containers, strings, math types, and wrappers for engine capabilities.
- Editor integration: Blueprint compilation, asset actions, source navigation, hot reload, wizards, and diagnostics.
- Rust workspace: runtime core, procedural macros, code generators, engine bindings, and build tooling.
- Templates and resources: project templates, plugin templates, icons, and plugin content.
- Build automation: script sources for the Unreal build and packaging pipeline.

Build automation sources are part of the plugin sources; their compiled output and intermediate records are generated artifacts. Generated artifacts should not enter source control and can be regenerated by a standard build after being cleaned.

Project-level directories carry only project scripts, generated bindings, deployed output, and editor state, and never modify the engine installation. Build intermediates and deployed output can both be deleted and rebuilt; the project script workspace is the only project-level script asset that belongs in version control.

## Upgrading ABI and reflection snapshots

| Version line | Current | What it controls |
|---|---|---|
| `host-abi` | `6` | Host table, DLL handshake, and required bindings |
| `class-abi` | `24` | Script class descriptors |
| `type-abi` | `9` | Script enum, struct, interface, and delegate descriptors |
| `reflection-schema` | `2` | Existing UHT JSON schema (`schemaVersion`) |
| `reflection-ir` | `1` | Required exporter/codegen stamp (`irVersion`) |

These versions are independent of deployment manifest schemas, individual binding key versions, and optional host capabilities. A current snapshot does not guarantee support for every reflected signature.

1. Close the editor and any running game. Update the Rureal host and Rust dependencies together, including dependencies in external script crates.
2. Remove stale generated artifacts: `<Project>/Intermediate/Rureal/Reflection`, affected Cargo build output (including generated bindings), and affected staged libraries and `*.RurealLoad.json` manifests under `<Project>/Binaries/Rust/<Platform>`. Remove any stale generated `RurealLoadOrder.json`. Keep script sources and record dependency, unloadability, and feature settings before deleting manifests or other outputs.
3. Clean-rebuild the intended Unreal target so UBT reruns UHT with the current `RurealGlue` exporter. UHT writes `*.rureal.json` under `<Project>/Intermediate/Rureal/Reflection`. Unset `RUREAL_REFLECTION_DIR` to consume that output, or point it at a freshly exported corpus for the same target. This override is for Cargo and staging; it does not redirect UHT output.
4. Let the post-build step rebuild and stage the project script module. For external crates not staged by the Unreal build, run `cargo xtask stage` from `<Project>/Plugins/Rureal/Rust` with `--project` set to the absolute project directory, `--manifest` set to the external crate's absolute `Cargo.toml` path, and `--versioned --target <Name> --target-type <Type> --configuration <Configuration> --platform <Platform>` matching the Unreal build. With `--manifest`, staging reads the package name from that file unless you select a package explicitly. `--target-type Editor` enables editor script code; `--editor` remains a shorthand for editor mode, not a substitute for the full build identity. See the [C++/Rust template](Templates/Blank/README.md) and [Rust-only template](Templates/RustOnly/README.md).
5. Reapply deployment settings when staging: repeat `--dependency <Module>` as needed, use `--not-unloadable` or `--unloadable` for an explicit unload policy, and pass `--features` if needed. Use `--load-order` on the last staging invocation if you need to regenerate `RurealLoadOrder.json` for that build. Repeat export, rebuild, and staging for each required target and configuration before repackaging from fresh output. These steps describe the source workflow, not verification of Cook, Package, or a packaged cold start.

Host ABI 6 removes the required `GetArrayRawData` binding. ABI 5 hosts and script DLLs cannot be mixed with ABI 6 in either direction. The host checks the DLL's exported version before entry, and the Rust entry checks the host table version before using bindings. RFT2, introduced in ABI 5, is unchanged and still required for plain and empty `FText`.

Schema v1 snapshots and schema v2 snapshots with a missing or mismatched `irVersion` are rejected. Rebuild and restage the DLLs and re-export incompatible snapshots rather than editing version fields or reusing stale generated Rust. The legacy `<Module>.RurealLoad.json` can still supply dependency and unloadability settings to `stage` before it is replaced by `<Module>.<Configuration>.<TargetType>.RurealLoad.json`; that is not compatibility with an old ABI or IR. See the [ABI contract and release checklist](Docs/Abi-Contract.zh-CN.md).

Rust source migration:

- **Wide integers:** Legacy `Number` reads return `NaN` and writes fail for `i64`, `u64`, and enums with 64-bit storage, even for small, exactly representable values. Use the exact `Bits` APIs or typed integer accessors instead.
- **Declaration defaults:** Scalar `i64`/`u64` properties in `#[uclass]` and fields in `#[ustruct]` reject an explicit `default`, even `0`. Omit it for implicit zero; set nonzero values at runtime through typed APIs.
- **Map and set insertion:** The safe property APIs `map::add` and `set::add` now take `&OwnedScriptValue` instead of `&ScriptValue` (both key and value for maps). Use `ToOwnedScriptValue` or an owning constructor. The raw frame methods `add_param_map_value` and `add_param_set_value` on `CallBuffer` and delegate `ContainerInputs` still take `&ScriptValue` and are `unsafe`: any non-null string payload must point to readable, NUL-terminated UTF-8 that stays valid and unchanged until the call returns. Generated container wrappers keep those buffers alive internally.
- **Raw struct copies:** Generated call wrappers that copy top-level struct parameters or returns byte-for-byte, including their `_with_defaults` variants, are now `unsafe`. Before adding an `unsafe` call, verify and document how it meets the generated `# Safety` contract: matching live field offsets and representations, valid initialized bytes, and non-overlap and ownership requirements for the copy. `Copy`, slot path/size checks, and `assert_layouts` are not proof of compatibility.
- **Byte-backed enums:** A top-level call-frame enum stored as `FByteProperty` can be exported as `uint8` (`u8` in Rust), even if the enum declaration is wider. Check the regenerated signature before passing or expecting the enum newtype.

## Limitations

Rureal is still growing and should not currently be described as a complete replacement for UnrealSharp or C++.

Generated bindings cover function calls plus enum/flags, property accessors, verified structs, common containers, typed single/multicast/sparse delegate operations (including single-cast return values, pure out parameters, scalar/string InOut, and object/class/interface parameters), and Blueprint/native events dispatched through `ProcessEvent`. Native RPCs use `ProcessEvent`'s callspace logic so remote sends and local execution follow the same engine rules. Unsupported signatures (for example unsupported delegate container element types, non-native RPCs with returns or out parameters, CustomThunk or wildcard signatures, optional or weak/lazy call-frame slots, float map keys, and nested container frames) are isolated per member with stable reason codes rather than failing the whole batch; they still do not appear in the binding output. Source support for delegates includes selected non-nested array/map/set inputs and single-cast outputs and returns; map keys and set elements are restricted to supported integer types. This is not a claim of Unreal runtime or packaging verification for those combinations. `FText` values preserve their localization namespace, key, and source string while exposing display text.
- **Dispatch and replication**: The generated forward-call path supports ordinary native functions, including static calls, as well as the event and RPC paths described above. Frame support is checked per signature and slot; weak and lazy reference slots are not supported. Script classes cannot yet derive from another script class; such declarations are rejected at registration with a diagnostic pointing to an engine base class, because a derived instance does not carry the parent's Rust state. Script functions can return arrays, maps, sets, and single values, while optional containers still need out parameters. Blueprint/native events and native RPCs use `ProcessEvent` callspace dispatch; non-native RPCs with returns or out parameters, wildcard signatures, and custom thunks still require typed adapters. Generated properties requesting `FieldNotify` are rejected at registration because dynamic UClasses cannot implement the native `INotifyFieldValueChanged`; FieldNotify is available through a hand-written native adapter (`RsFieldNotifyAdapter`), which is validated by `Rureal.Runtime.FieldNotifyAdapter`. User-defined custom replication conditions are not supported on generated classes: `custom_replication` is rejected during generation, and those fields remain accessible locally but are excluded from replication.
- **Struct layout**: Struct mirroring only covers verified fixed-size value types. Structs containing references, containers, bitfields, or hidden layout are not mirrored byte-for-byte, to avoid memory misalignment; script struct fields use the exact integer path instead of an `f64` round trip. Some common engine capabilities still require a hand-written adapter.
- **Hot reload**: There is no managed-runtime-level in-place patching. When live script instances exist, reload queues until those instances are destroyed; modules marked non-unloadable block reload, and background tasks must drain before a module can be released. This is a safety tradeoff, not a complete instant hot update.
- **Platform support**: Only Win64 is currently certified. Win64 / UE 5.8 is verified for Editor Development (144 automation tests), Game Development, and Game Shipping (build, Cook, Package, and packaged cold start). Editor Shipping is `Unsupported` because the engine does not support that configuration. Mac, Linux, Arm64, Client/Server, other targets, and other UE versions are `NotRun`; do not infer cross-platform behavior from the Win64 build.
- **Modules and packaging**: Cross-module dependencies can be declared in load manifests and are ordered by the host; automatic inference and cross-platform builds are still being refined. Win64 Game Development and Shipping now pass end-to-end build, Cook, Package, and packaged cold start for the fixture project; Editor packaging, Client/Server, and cross-platform packaging remain `NotRun` and still need coverage.
- **Performance**: Reflected calls carry one extra layer of layout resolution and parameter-frame overhead compared with static bindings. High-frequency calls, container-intensive workloads, and large structs need careful evaluation; caching, marshaling, and batching of generated code still have room for improvement.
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
