# Win64 packaged SCS node GUID migration/verification (M4-04)

This is the reproducible migration and verification entry for the stable parent
SCS node GUID change. It uses the existing packaged `Rureal.ProbePackagedScs`
check and the offline [Test-RurealScsNodeGuid.ps1](Test-RurealScsNodeGuid.ps1)
verifier. It does not build, Cook, launch the Editor, or modify content.

Keep this entry beside the [packaged SCS fixture](../../Docs/Packaged-Scs-Fixture.md)
and the package/startup evidence it refers to. A source tree, a staged package,
or a receipt without these checks is not evidence that a cooked override still
resolves.

## Stable identity

The runtime derives every generated parent SCS node GUID from the lowercased
script class and component variable name:

```text
RurealSCSNodeV1|<class>|<component>
```

It hashes the UTF-8 identity with SHA-1, reinterprets digest bytes 4..19 as four
little-endian `uint32` values, and formats them as the 32-digit GUID. This is
`MakeStableScsNodeGuid` in `RsScriptClasses.cpp`. The editor, Cook, and packaged
process therefore share the same identity without a GUID field in the Rust ABI
descriptor. Renaming the Rust class or component intentionally changes it.

The fixture vector is:

| Class | Component | Stable parent GUID |
| --- | --- | --- |
| `ATestRustActor` | `mesh` | `fbdb3ea09345424bbc3ddb0e29c71f5b` |

Recompute it or check the fixed vectors without Unreal Engine:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Test-RurealScsNodeGuid.ps1' -SelfTest
& '.\Plugins\Rureal\Build\Scripts\Test-RurealScsNodeGuid.ps1' `
    -ClassName ATestRustActor -ComponentName mesh
```

## Detect a stale cooked override key

A Blueprint child persists an inherited component override under the parent SCS
node GUID that existed when the child was saved and cooked. The packaged probe
accepts the record only when its serialized `FComponentKey` GUID matches the
runtime parent node GUID. The probe writes one receipt per fresh run ID to
`Saved/Rureal/PackagedScsProbe/<run-id>.txt`.

Classify a receipt with the offline verifier:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Test-RurealScsNodeGuid.ps1' `
    -Receipt '<game>/Saved/Rureal/PackagedScsProbe/<run-id>.txt' `
    -OutputPath '<evidence>/scs-node-guid-verification.json'
```

The verifier reports one of these results:

| Receipt | `result` | `recookRequired` | Meaning |
| --- | --- | --- | --- |
| Starts with `PASS:` | `Passed` | `false` | The cooked override key matched the stable runtime parent. |
| `FAIL:` names `serialized <X>, runtime <Y>`, where `Y` equals the expected stable GUID and `X` differs | `StaleCookedOverrideKey` | `true` | The child was cooked against a different or older parent identity. Recreate the override, save the child, and recook. |
| `FAIL:` names `serialized <X>, runtime <Y>`, where `Y` differs from the expected stable GUID | `RuntimeIdentityMismatch` | `false` | The packaged runtime parent identity itself differs. Check the class/component names and the packaged source revision; this is not a stale-key-only recook. |
| `FAIL:` contains `no inherited SCS override record` | `MissingCookedOverride` | `true` | The child has no override to resolve. Create or recreate it, save, and recook. |
| Another `FAIL:` | `ProbeFailed` | `false` | Another probe check failed. Read the receipt and `LogRurealPackagedScsProbe`; do not claim migration from a failed run. |

A stale GUID is fail-closed. The probe does not apply the override, and a
descriptor registration, a template that merely exists, or an old receipt is not
evidence that the override applies.

## Probe plan

Use a Development packaged standalone game built from this source revision that
includes the cooked Blueprint child `/Game/BP_Test.BP_Test_C`. Use a fresh
nonzero 32-digit hex run ID for every attempt. The Editor, PIE, commandlets, and
Shipping are not supported. Never overwrite an existing receipt.

### Preconditions

1. Confirm the package includes the staged `rureal_template` library, the
   existing load manifest, and the cooked child. Keep the package report and
   archive identity with the probe evidence.
2. Record the class/component names used to build the package and run the
   verifier's `-SelfTest`. If either name changed, treat the expected GUID as a
   new identity rather than a stale key.
3. Start from a fresh standalone process. The fixture registers its probe-only
   attachment class for the process lifetime; one invocation per process.

### Reproducible command-line entry

Launch the packaged Game with the probe run ID. The probe waits for a playable
standalone game world, runs the same checks as the console command, and writes
the receipt without an interactive console:

```powershell
$RunId = [guid]::NewGuid().ToString('N')
$UserDir = '<evidence>/user'
$LogPath = '<evidence>/game.log'
& '<archive>/Windows/RurealTemplate/Binaries/Win64/RurealTemplate.exe' `
    "-RurealPackagedScsProbe=$RunId" `
    -nullrhi -unattended -nosplash `
    "-userdir=$UserDir" "-abslog=$LogPath"
```

`ProjectSavedDir()` follows the supplied user directory on UE 5.8, so the receipt
is under `<evidence>/user/Saved/Rureal/PackagedScsProbe/<run-id>.txt`. Stop the
Game after the process exits or after the receipt and log are collected. Do not
reuse the run ID.

### Manual console entry

If the process is already running, run the console command in the loaded
standalone game world:

```text
Rureal.ProbePackagedScs <run-id>
```

Read the same receipt path under the running Game's `ProjectSavedDir()`. The
command does not exit the Game. Do not run the console command after the
command-line entry has already attempted the probe in that process.

### Collect and classify

Keep the receipt, `game.log`, the package/startup identity, and the verifier
JSON together. Run the verifier on the receipt. A missing receipt is not a pass;
check `LogRurealPackagedScsProbe` and `LogRureal` for rejected input, write
errors, registration details, or a missing cooked child package.

## Migration when the receipt is stale

`StaleCookedOverrideKey` means the cooked child's inherited `mesh` override still
carries an old serialized parent key. The source-side stable identity is correct
when the verifier's `runtimeGuid` equals `expectedStableGuid`; do not "fix" the
runtime to match the old serialized value.

1. Open the Blueprint child `/Game/BP_Test` in the Editor against the current
   parent class.
2. Recreate the inherited `mesh` component override against the current parent
   SCS node. Saving a child that merely retains the old record is not enough.
3. Save the child and recook the package against this source revision.
4. Launch a fresh packaged process with a new run ID and repeat the probe. Only
   a new `PASS:` receipt, or a verifier `result` of `Passed`, closes the
   migration.
5. If the new receipt reports `RuntimeIdentityMismatch`, stop and recheck the
   class and component names and the packaged source revision. Recooking alone
   does not make a different runtime identity match.

## Evidence checklist

- The exact run ID, probe entry used (command line or console), and process ID.
- The package/startup identity: executable, load manifest, library SHA-256, and
  archive path.
- The fresh receipt under `Saved/Rureal/PackagedScsProbe/`.
- The verifier JSON, including `expectedStableGuid`, `serializedGuid`,
  `runtimeGuid`, `result`, and `recookRequired`.
- `game.log` and `LogRurealPackagedScsProbe` / `LogRureal` excerpts.
- For a stale result: the child asset path, the recreate/save/recook steps, and
  the fresh post-recook receipt.

## Non-claims and remaining runtime evidence

This entry defines the reproducible detection, migration, and probe plan. It
does not itself build, Cook, package, or launch UE. It covers the cooked child's
inherited SCS root and override record in a packaged standalone process, not
Blueprint compilation or reinstance (not possible in a cooked process), a
runtime-observable value override, a rootless or multiple-root graph, or
FieldNotify. The packaged probe must be run against a package built from this
source revision with the child saved and cooked against the current parent.
