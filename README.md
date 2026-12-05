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
- **Build toolchain**: Engine reflection metadata export, Rust binding generation, script module build and deployment, and runtime tier selection by target type and build configuration. Generated output is a build artifact and does not enter source control.
- **Validation**: Rust unit tests, macro and type-system tests, editor automation, Blueprint and PIE smoke tests, and call-stack benchmarks. Coverage is still expanding; current results only describe what has actually been tested.

## Behavior

1. **Build phase**: The engine's reflection exporter walks the available reflected types and produces intermediate descriptions organized by module. The Rust build then reads these descriptions and generates engine bindings; script modules are compiled into dynamic libraries and deployed to the project's runtime directory according to target platform and build configuration. The deployment step is triggered automatically after an Unreal build, so a standard build requires no extra manual generation.
2. **Load phase**: The host scans module descriptions in the runtime directory, prefers a complete `RurealLoadOrder.json`, and otherwise loads dynamic libraries in dependency order, using priority/name order within each dependency wave. Each module registers its enums, structs, delegates, interfaces, and script classes at its entry point; structs are registered with dependency-aware retries, and script classes are compiled and attached after engine initialization. Registration failures are reported with clear diagnostics instead of silently crashing the host.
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

## Limitations

Rureal is still growing and should not currently be described as a complete replacement for UnrealSharp or C++.

- **Type coverage**: Generated bindings currently focus on function calls. Strongly typed enums, property accessors, complex structs, native delegates, and some containers are not yet fully generated; engine APIs involving these types may not appear in the binding output.
- **Struct layout**: Struct mirroring only covers verified fixed-size value types. Structs containing references, containers, bitfields, or hidden layout are not mirrored byte-for-byte, to avoid memory misalignment; this also means some common engine capabilities cannot yet be called directly.
- **Hot reload**: There is no managed-runtime-level in-place patching. When live script instances exist, reload queues until those instances are destroyed; modules marked non-unloadable block reload, and background tasks must drain before a module can be released. This is a safety tradeoff, not a complete instant hot update.
- **Modules and packaging**: Cross-module dependencies can be declared in load manifests and are ordered by the host; automatic inference, packaged output, and cross-platform builds are still being refined. Validation currently concentrates on editor and development builds; release builds, Cook, Package, and combinations across platforms still need ongoing coverage.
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
