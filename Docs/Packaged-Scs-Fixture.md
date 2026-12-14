# Packaged SCS attachment fixture (M4-04)

The external template's `Rureal.ProbePackagedScs` console command is a historical fixture for a packaged Development game. It is independent of the packaged content runner and adds no map, Rust descriptor, or cook rule. The only new native type is a probe-only `USpringArmComponent` subclass described below. The command also loads the existing cooked Blueprint child `/Game/BP_Test.BP_Test_C`, which must be cooked and staged in the same package.

The original fixture was exercised by a packaged probe run that returned a `PASS:` receipt, with the `/Game/BP_Test` inherited override rebuilt and saved via `rureal.MigrateScsOverride`. See [Evidence](#evidence) for the receipt location and the exact entry points. The `PASS` covers the checks listed under [What it checks](#what-it-checks); it does not cover the boundaries listed under [Remaining limits](#remaining-limits). Some of those boundaries now have plugin-local source fixtures, but those fixtures are unexecuted and do not extend the packaged receipt.

## Running after a separate build and package

1. Use a freshly packaged Development game with the existing `rureal_template` Rust library and load manifest staged normally. The package must include the existing cooked Blueprint child `/Game/BP_Test` (generated class `/Game/BP_Test.BP_Test_C`). Launch a fresh standalone process and wait until its startup map is playable. The editor, PIE, commandlets, and Shipping are not supported.
2. Either launch the packaged Game with `-RurealPackagedScsProbe=<run-id>` to run the same probe after a playable standalone game world exists, or run `Rureal.ProbePackagedScs <run-id>` in the in-game console, replacing `<run-id>` with a fresh nonzero GUID in 32-digit hex form (no hyphens). Use one invocation per process: the attachment fixture class stays registered for that process, even though all spawned actors are destroyed after their checks.
3. Read `Saved/Rureal/PackagedScsProbe/<run-id>.txt` under the running game's project Saved directory. The file name uses the normalized lowercase 32-digit form of the run ID. A fresh `PASS:` receipt means all instance checks completed, including the cooked Blueprint child check. A `FAIL:` receipt names the first failed check. No new receipt is not a pass; check `LogRurealPackagedScsProbe` and `LogRureal` for rejected input, write errors, registration details, or a missing cooked child package. Existing receipts are never overwritten. The command does not exit the game.

## Evidence

The Dev3 packaged run produced a `PASS:` receipt with no `FAIL:` line, covering the instance checks and the cooked Blueprint child check described below.

- **Receipt:** `D:/Evidence/RurealG2-M4-04-Dev3` (the packaged SCS probe receipt directory for that run; a fresh `PASS:` receipt was written there).
- **Probe entry:** launch the packaged Game with `-RurealPackagedScsProbe=<run-id>`, or run `Rureal.ProbePackagedScs <run-id>` in the in-game console, as described in [Running after a separate build and package](#running-after-a-separate-build-and-package).
- **Override migration:** `rureal.MigrateScsOverride` was run to rebuild the inherited override record on `/Game/BP_Test` and save the child. This is the migration step from [Win64PackagedScsMigrationProbe.md](../Build/Scripts/Win64PackagedScsMigrationProbe.md), which documents the rebuild-and-save flow and the `StaleCookedOverrideKey` detection when a cooked child predates the identity change.
- **GUID self-test:** `Test-RurealScsNodeGuid.ps1 -SelfTest` reproduces the stable `ATestRustActor`/`mesh` GUID vector without Unreal Engine (see [Stable parent SCS node identity](#stable-parent-scs-node-identity)).

## What it checks

- The staged Rust `ATestRustActor` spawns with an exact `UStaticMeshComponent` in its reflected `mesh` field. The component is the actor's unattached root.
- The runtime registers a fixture descriptor based on `AStaticMeshActor`. A spawned instance retains the inherited native mesh root, attaches an SCS `URurealPackagedScsSpringArm` directly to that root with no socket, and attaches an SCS `USceneComponent` to that spring arm's `SpringEndpoint` socket.
- Both paths read component properties on spawned actors and check exact classes, ownership, registration, and creation method. A descriptor being accepted or a template existing is not sufficient for a pass.
- The cooked Blueprint child `/Game/BP_Test.BP_Test_C` loads as a `UBlueprintGeneratedClass` whose direct super is the staged `ATestRustActor` class. A spawned instance constructs exactly the inherited `mesh` SCS node as the unattached root: an owned, registered `UStaticMeshComponent` with `SimpleConstructionScript` creation method, and no second SCS component from the child's inactive default scene root.
- The child's `UInheritableComponentHandler` has an SCS override record for the inherited `mesh` node, owned by the staged parent class. The record's template is a separate compatible `UStaticMeshComponent`, and its cooked instancing data has a valid template class and template name. The record is accepted only when its serialized SCS key GUID matches the runtime parent node. The runtime derives each generated parent SCS node GUID deterministically from the script class and component names, so the editor, cooked asset, and packaged runtime share one identity and a cooked override resolves without reinstance. A child cooked against a different or older parent node GUID fails closed: the probe reports the serialized/runtime GUID mismatch instead of claiming the override was applied. Because the payload descriptor has no GUID field, node identity is name-derived rather than carried across the Rust ABI.
- The current asset's inherited override record has an empty `ChangedPropertyList`; cook-time gathering also skips editor-only properties. On this fixture a matching key has no runtime-observable value change to compare, and the check does not inspect changed property values. It covers the cooked record, key match, and cooked-data identity, not a value override.
- `URurealPackagedScsSpringArm` is a probe-only `USpringArmComponent` subclass that reports `SpringEndpoint` from `DoesSocketExist`. The engine class advertises the same socket through `HasAnySockets` and `QuerySupportedSockets`, but inherits `USceneComponent::DoesSocketExist`, which returns false; that revision's descriptor validation used only `DoesSocketExist`. The child attachment therefore exercises the socket path through the subclass, not the unmodified engine base class.

## Stable parent SCS node identity

Blueprint children persist inherited component overrides as the parent SCS node GUID. The runtime therefore derives every generated parent node GUID deterministically from the lowercased script class and component variable name (`RurealSCSNodeV1|<class>|<component>`), so the editor, cook, and packaged processes agree. The C ABI descriptor has no GUID field, so the identity is name-based; renaming a Rust component intentionally changes it. For this fixture `ATestRustActor`/`mesh` resolves to `fbdb3ea09345424bbc3ddb0e29c71f5b`; `Test-RurealScsNodeGuid.ps1 -SelfTest` reproduces that vector without Unreal Engine.

This is fail-closed. A child cooked against an older or different parent GUID keeps the old serialized key, cannot select the override, and the probe writes a `FAIL:` receipt with both GUIDs. Recreate the override against the current parent in the editor, save the child, and recook it. A descriptor-only registration, a template that merely exists, or a stale cooked record is not evidence that the override applies.

The reproducible migration and verification entry is [Win64PackagedScsMigrationProbe.md](../Build/Scripts/Win64PackagedScsMigrationProbe.md) with [Test-RurealScsNodeGuid.ps1](../Build/Scripts/Test-RurealScsNodeGuid.ps1). It recomputes the stable identity, classifies a fresh receipt as `StaleCookedOverrideKey` (recook required) or `RuntimeIdentityMismatch`, and records the probe plan and evidence checklist.

This exercises SCS construction in a packaged process, not Blueprint compilation or reinstance: the Rust class is reconstructed from the staged library, the attachment class is generated on demand from a C++ descriptor, and the cooked Blueprint child is loaded from its staged package. The `PASS` receipt listed under [Evidence](#evidence) confirms the checks above on the packaged Dev3 run; it does not extend coverage to the boundaries below.

The cooked child must be saved and cooked against this source revision: an asset authored before the deterministic GUID change still carries the old serialized key. In that case the probe reports the mismatch (`FAIL:` naming the GUID pair, or a `StaleCookedOverrideKey` classification from the migration entry), and the override must be recreated and the child recooked before a `PASS` can be claimed. The `rureal.MigrateScsOverride` step in [Evidence](#evidence) is that recreate-and-save step for the current asset.

## Plugin-local M4-04 additions (source only)

These scenarios require no external Template project, Rust library, saved map or asset **for Editor automation**. They construct script classes through the host's V2 descriptor path with unique names and owned storage. Registrations remain until host teardown. Worlds are isolated and destroyed on exit; Blueprint children are transient. The following names describe assertions in source, **not new execution evidence**.

| Automation under `Rureal.Runtime.SCS.` | What the fixture observes |
| --- | --- |
| `DescriptorValidation` | Existing rejections plus reserved fallback names/fields, two explicit roots, an explicit root replacing an inherited root, local/self attachment cycles, aliasing one native subobject, incompatible or attached native overrides and an invalid spring-arm socket. |
| `RootMatrix` | Real spawns: empty Actor stays rootless; a non-scene-only graph has one registered fallback; multiple free scenes choose the first eligible declaration unless a later explicit root wins. Checks a forward attachment, the unmodified engine spring arm's `SpringEndpoint`, CDO slots and exact SCS counts. |
| `NativeClassOverride` | `AStaticMeshActor.StaticMeshComponent` is replaced with `UInstancedStaticMeshComponent` using the **subobject** name, not the property spelling. Checks the CDO and two spawns, native creation method, sibling and socket attachment, independent instances and unchanged native defaults. Requires the UE 5.8 `[Kismet] bAllowNativeComponentClassOverrides` setting. |
| `NativeOverrideWithoutScs` | An override-only class keeps the native subobject substitution, creates no SCS and no fallback, leaves the overridden native root unattached, and does not mutate the parent CDO. Shares the UE 5.8 `[Kismet] bAllowNativeComponentClassOverrides` prerequisite. |
| `InheritedSocket` | Uses the M4-03 direct script inheritance contract (`DeclaredInstanceState` on both descriptors). An explicit child attaches to an inherited **non-root** arm socket and a free sibling to the inherited root. Falling back to the actor root cannot satisfy the socket assertion. |
| `DefaultRootReplacement` | A real Blueprint child of a rootless script parent first spawns with an active default root and a spring arm. Adding a local pivot promotes it and reparents the arm. Repeated validation, structural recompile, replacement by name, fresh spawn, parent default and absence of duplicate roots are checked. |
| `GeneratedInstanceReinstance` | Uses `ATestRustActor` when staged; otherwise explicitly reports a plugin-local V2 parent. Compiles a transient child with an inherited mesh override, local arm and socket child. Re-resolves the handler after compile, checks `CastShadow` and nonzero `TranslucencySortPriority`, gathers actual changed-property lists with `FBlueprintEditorUtils::BuildComponentInstancingData`, builds a separate binary cache, restores a component via `CreateComponentFromTemplateData`, and checks a fresh child against its parent. This is not a Cook. |
| `InheritedClassChange` | Changes a fixture-only script parent's **SCS template** from static to instanced static mesh without changing the compatible reflected slot or owner/GUID. Full child compilation must discard the old incompatible override. Checks reinstanced and fresh actors, recreated override values and unchanged parent values. Models the template stage, not a DLL reload or an automatic migration of user edits. |
| `MultiPIEInstances` | Two simultaneous `EWorldType::PIE` worlds with distinct packages, context IDs and same-named actors of one generated Blueprint class. Checks the full registered tree, edits/detaches one instance, destroys its world, and checks the survivor and a fresh spawn. Does not launch Play-In-Editor sessions, duplicate maps, create net drivers or run multiple processes. |

`RootMatrix`, `NativeClassOverride`, `NativeOverrideWithoutScs` and `InheritedSocket` also have `ClientContext` when development automation is compiled in. An isolated game world in Editor is **not** a cooked Game. Runtime fixtures are in `Source/Rureal/Private/Runtime/RsScs*`; the Blueprint fixtures are in `Source/RurealEditor/Private/Diagnostics/RsScs*`.

### Host integration and graph rules

`Source/Rureal/Private/Runtime/RsComponentGraph.{h,cpp}` factors component compilation out of the separately owned `RsScriptClasses.cpp`. Include `Runtime/RsComponentGraph.h`. In `CompileScriptClass`, replace the entire component block **after** the `AddCppProperty` loop, from `const int32 ComponentCount = Descriptor->ComponentCount;` through `PopulateComponentOverrides(BaseClass, OwningBlueprint, Descriptor);` inclusive, with:

```cpp
FString ComponentError;
if (!Rureal::Internal::BuildComponentGraph(*NewClass, OwningBlueprint, *Descriptor, ComponentError))
{
    return Fail(*ComponentError);
}
```

Remove the former anonymous-namespace `MakeStableScsNodeGuid` and `PopulateComponentOverrides` definitions, retaining the namespace closing brace. Do not run two graph builders. After `NewClass->bDeferredCreation = false;` following `GetDefaultObject(true)`, before writing defaults, add:

```cpp
if (!Rureal::Internal::CheckComponentDefaults(*NewClass, ClassDefaultObject, ComponentError))
{
    return Fail(*ComponentError);
}
```

The [adapter policy](FieldNotify-Adapter.md#host-integration) has a separate pre-constructor call. The new graph retains V1 GUIDs, validates before linking nodes, uses actual subobject names on **both** the generated class and editor Blueprint before CDO construction, and checks that the native constructor honored the class override. The managed Blueprint compiler mirrors the host's authoritative graph rather than appending nodes. An override is not another SCS node. Named sockets must either exist directly or be advertised by the parent. Non-scene-only scripts need an explicit fallback in non-editor builds because UE's automatic placeholder validation is editor-only. The host adds a read-only reflected `DefaultSceneRoot` slot for this case in both configurations, after UE chooses the node name but before linking. This changes the layout of non-scene-only classes; rebuild dependent Blueprints and recook them together. No SCS is synthesized for zero local components. A default placeholder on the **same** graph may be replaced; a parent's active root executes first and cannot be replaced by pretending a child root is unattached. An explicit replacement of an already active inherited root is rejected, not silently demoted. No class changes are made to native parents or saved user Blueprints.

### Separate cooked value probe

`Source/Rureal/Private/Runtime/RsScsCookedValueProbe.cpp` adds `Rureal.ProbeCookedScsValue` only in a non-editor Development game. It does not install or replace the template command. Supply a separately cooked, staged direct Blueprint child of a registered script actor with **one** reflected SCS mesh root. Set the inherited mesh's `TranslucencySortPriority` to a known nonzero integer different from the parent's, save and recook with Blueprint fast-path component instancing data. Do not use a construction script that rewrites the value. No such asset is supplied or modified here.

```text
Rureal.ProbeCookedScsValue <script-name> <cooked-child-class-path> <mesh-field> <expected-priority>
```

Invoke in a playable standalone cooked world. The class path must be a `/Game/...` object path ending in `_C`. The probe checks the exact direct parent, stable key selection, separate compatible override, changed-property entry and cached fast-path stream, then spawns a parent and two independent children and checks exact registered root types and actual values. It destroys only its own actors and writes `PASS: cooked SCS value ...` or `FAIL: cooked SCS value: ...` to `LogRureal`, **not** a template receipt. No log, disabled fast path, stale key, empty change list or a matching parent value is not evidence of a value override. The old `BP_Test` receipt above cannot satisfy this independent gate.

## Remaining limits

The original packaged `PASS` receipt does **not** cover the following. The plugin-local sources above now include fixtures for several of these boundaries, but those fixtures are unexecuted, run in an isolated editor or game world, and do not extend that receipt:

- **Multi-root or rootless SCS graphs.** The packaged fixture uses a single native root with a linear attachment chain. The editor-world `Rureal.Runtime.SCS.RootMatrix` source fixture constructs an empty rootless graph, a single fallback root, multiple free scenes and a two-explicit-root rejection; it is unexecuted and does not run in a packaged process.
- **Default scene root replacement.** The packaged child's inactive default scene root is only checked to contribute no second SCS component. The `Rureal.Runtime.SCS.DefaultRootReplacement` source fixture promotes a default root, reparents an arm, recompiles and replaces by name; it is unexecuted and does not cover a cooked asset.
- **Component class changes.** The packaged override record is validated for node identity, template class compatibility and cooked instancing data, but not for changing an inherited component's class. The `Rureal.Runtime.SCS.InheritedClassChange` source fixture changes a fixture-only script parent's SCS template from static to instanced static mesh and forces child recompilation; it is unexecuted, models the template stage, and does not migrate user edits or perform a DLL reload.
- **Multiple PIE SCS instances.** The packaged probe runs in a standalone process. The `Rureal.Runtime.SCS.MultiPIEInstances` source fixture uses two simultaneous `EWorldType::PIE` worlds with distinct packages; it does not launch Play-In-Editor sessions, duplicate maps, create net drivers or run multiple processes, and it is unexecuted.
- **Reinstance.** Not possible in a cooked process and therefore not covered by the receipt. The `Rureal.Runtime.SCS.GeneratedInstanceReinstance` source fixture checks an editor-world Blueprint child after compilation; it is not a Cook and is unexecuted.
- **Runtime-observable value overrides.** The packaged fixture's override record has an empty `ChangedPropertyList`; a value override with a runtime-observable changed property is not exercised. The separate `Rureal.ProbeCookedScsValue` source probe requires a cooked asset that is not supplied or modified here, and it has no run result.
- **FieldNotify via SCS.** FieldNotify subscription/notification is out of scope for this fixture and is covered separately by the native adapter fixture (`Rureal.Runtime.FieldNotifyAdapter`, see [FieldNotify-Adapter.md](FieldNotify-Adapter.md)), which has its own limits.
