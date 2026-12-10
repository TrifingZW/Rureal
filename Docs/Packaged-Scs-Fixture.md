# Packaged SCS attachment fixture (M4-04)

The template's `Rureal.ProbePackagedScs` console command is a fixture for a packaged Development game. It is independent of the packaged content runner and adds no map, Rust descriptor, or cook rule. The only new native type is a probe-only `USpringArmComponent` subclass described below. The command also loads the existing cooked Blueprint child `/Game/BP_Test.BP_Test_C`, which must be cooked and staged in the same package.

The fixture is exercised by a packaged probe run that returned a `PASS:` receipt, with the `/Game/BP_Test` inherited override rebuilt and saved via `rureal.MigrateScsOverride`. See [Evidence](#evidence) for the receipt location and the exact entry points. The `PASS` covers the checks listed under [What it checks](#what-it-checks); it does not cover the boundaries listed under [Remaining limits](#remaining-limits).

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
- `URurealPackagedScsSpringArm` is a probe-only `USpringArmComponent` subclass that reports `SpringEndpoint` from `DoesSocketExist`. The engine class advertises the same socket through `HasAnySockets` and `QuerySupportedSockets`, but inherits `USceneComponent::DoesSocketExist`, which returns false; the runtime's descriptor validation uses `DoesSocketExist`. The child attachment therefore exercises the socket path through the subclass, not the unmodified engine base class.

## Stable parent SCS node identity

Blueprint children persist inherited component overrides as the parent SCS node GUID. The runtime therefore derives every generated parent node GUID deterministically from the lowercased script class and component variable name (`RurealSCSNodeV1|<class>|<component>`), so the editor, cook, and packaged processes agree. The C ABI descriptor has no GUID field, so the identity is name-based; renaming a Rust component intentionally changes it. For this fixture `ATestRustActor`/`mesh` resolves to `fbdb3ea09345424bbc3ddb0e29c71f5b`; `Test-RurealScsNodeGuid.ps1 -SelfTest` reproduces that vector without Unreal Engine.

This is fail-closed. A child cooked against an older or different parent GUID keeps the old serialized key, cannot select the override, and the probe writes a `FAIL:` receipt with both GUIDs. Recreate the override against the current parent in the editor, save the child, and recook it. A descriptor-only registration, a template that merely exists, or a stale cooked record is not evidence that the override applies.

The reproducible migration and verification entry is [Win64PackagedScsMigrationProbe.md](../Build/Scripts/Win64PackagedScsMigrationProbe.md) with [Test-RurealScsNodeGuid.ps1](../Build/Scripts/Test-RurealScsNodeGuid.ps1). It recomputes the stable identity, classifies a fresh receipt as `StaleCookedOverrideKey` (recook required) or `RuntimeIdentityMismatch`, and records the probe plan and evidence checklist.

This exercises SCS construction in a packaged process, not Blueprint compilation or reinstance: the Rust class is reconstructed from the staged library, the attachment class is generated on demand from a C++ descriptor, and the cooked Blueprint child is loaded from its staged package. The `PASS` receipt listed under [Evidence](#evidence) confirms the checks above on the packaged Dev3 run; it does not extend coverage to the boundaries below.

The cooked child must be saved and cooked against this source revision: an asset authored before the deterministic GUID change still carries the old serialized key. In that case the probe reports the mismatch (`FAIL:` naming the GUID pair, or a `StaleCookedOverrideKey` classification from the migration entry), and the override must be recreated and the child recooked before a `PASS` can be claimed. The `rureal.MigrateScsOverride` step in [Evidence](#evidence) is that recreate-and-save step for the current asset.

## Remaining limits

The packaged `PASS` receipt does **not** cover the following; none of them have been validated and none should be reported as passing:

- **Multi-root or rootless SCS graphs.** The fixture uses a single native root with a linear attachment chain. SCS graphs with more than one root, or with no root, are not constructed or checked.
- **Default scene root replacement.** The child's inactive default scene root is only checked to contribute no second SCS component; replacing or reparenting a default scene root is not exercised.
- **Component class changes.** The override record is validated for node identity, template class compatibility and cooked instancing data, but not for changing an inherited component's class (replacing `mesh` with a different `UStaticMeshComponent`-derived type, or changing the component class of an existing node in the child).
- **Multiple PIE SCS instances.** The probe runs in a packaged standalone process. SCS construction across multiple simultaneous PIE worlds/instances is not exercised.
- **Reinstance.** Not possible in a cooked process and therefore not covered; the fixture validates cooked-data identity, not live reinstance after a Blueprint edit.
- **Runtime-observable value overrides.** The fixture's override record has an empty `ChangedPropertyList`; a value override with a runtime-observable changed property is not exercised.
- **FieldNotify via SCS.** FieldNotify subscription/notification is out of scope for this fixture and is covered separately by the native adapter fixture (`Rureal.Runtime.FieldNotifyAdapter`, see [FieldNotify-Adapter.md](FieldNotify-Adapter.md)), which has its own limits.
