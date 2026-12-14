# UE 5.8 UBT release evidence (M5-05)

[Invoke-Win64ReleaseEvidence.ps1](Invoke-Win64ReleaseEvidence.ps1) retains its
original name and defaults. It collects one explicit UE platform and architecture
per run. [Invoke-RurealReleaseTarget.ps1](Invoke-RurealReleaseTarget.ps1) with
`-BuildOnly` selects one role; the underlying UBT collector also accepts multiple
target types (Editor and Game by default) in the Development and Shipping
configurations and writes one `release-evidence.json` report. It also records the
project and plugin output roots it observed before building, so a run can state
whether it started from clean inputs. It does not clean anything, and it does not
run UAT, Cook, Package, or a packaged Game. Keep it alongside the [Cook/Package
runner](Win64CookPackageEvidence.md) and the [packaged startup
runner](Win64PackagedStartupEvidence.md), which cover those separate steps. The
[release pipeline runner](Win64ReleasePipelineEvidence.md) composes all three
in order for Development and Shipping.

The evidence copy kept outside the repository (`D:/Evidence/RurealM505Final3`
for the current run) covers Win64 / UE 5.8 clean Editor Development and Game
Development/Shipping UBT builds, plus Game Cook/Package and packaged cold start.
Editor Shipping is not supported by Unreal Engine. Editor Cook/Package and
Editor cold start are out of scope. Client, Server, Mac, Linux and Arm64 have not
been executed.

## Certified target matrix (M5-05)

`RurealReleaseTargetMatrix.ps1` declares every row.
[Test-RurealTargetSupport.ps1](Test-RurealTargetSupport.ps1) reads that
declaration and performs a non-building precheck. The current matrix is:

| Platform | Architecture | Target | Configuration | Status | Reason |
| --- | --- | --- | --- | --- | --- |
| Win64 | x86_64 | Editor | Development | Passed | Win64 / UE 5.8 clean Editor UBT build evidence (Editor Cook/Package and cold start are out of scope) |
| Win64 | x86_64 | Editor | Shipping | Unsupported | Unreal Engine does not support Editor Shipping |
| Win64 | x86_64 | Game | Development | Passed | Win64 / UE 5.8 clean UBT, Cook/Package and cold-start evidence |
| Win64 | x86_64 | Game | Shipping | Passed | Win64 / UE 5.8 clean UBT, Cook/Package and cold-start evidence |
| Win64 | x86_64 | Client | Development/Shipping | NotRun | No reviewed Client UBT, Cook/Package or packaged cold-start evidence; the Game rows do not cover Client |
| Win64 | x86_64 | Server | Development/Shipping | NotRun | No reviewed Server UBT, Cook/Package or dedicated-server launch evidence; the Game/client rows do not cover Server |
| Win64 | arm64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | Arm64 was not built or launched |
| Mac | x86_64, arm64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | No reviewed Mac evidence |
| Linux | x86_64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | No reviewed Linux evidence |
| LinuxArm64 | arm64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | No reviewed LinuxArm64 evidence |
| Any declared pair | x86_64, arm64 | UncookedOnly (module kind) | Development/Shipping | NotRun | RurealAsyncBlueprint is UncookedOnly; no reviewed module-load evidence and no packaged artifact |

`UncookedOnly` is a plugin module kind, not a UE `TargetType`. It is declared here so
it cannot be mistaken for a tested packaged target.
`Test-RurealTargetSupport.ps1 -TargetTypes UncookedOnly` checks that `Rureal.uplugin`
declares it and always reports `Blocked`, never `Ready` or `Passed`.
`Invoke-RurealReleaseTarget.ps1` rejects it rather than asking UBT for a nonexistent
target.

Each row also carries `cookPackage`, `coldStart`, `coldStartKind`
(`PackagedClient`, `DedicatedServer` or `None`) and a per-step reason. A Server row
is a dedicated-server launch, not a client cold start, so it is labelled
`DedicatedServer` rather than being skipped or reusing client evidence. Editor is
not a packaged target, so both packaged steps are `NotRun` with a step reason.
Client and Server rows never reuse the certified Game evidence.

## Engine version boundaries

Only a version with reviewed evidence may be `Passed`. The current declaration is:

| UE version | Status | Reason |
| --- | --- | --- |
| 5.6 | NotRun | No reviewed UE 5.6 evidence; regenerate the UHT corpus and reverify ABI, deployment identity and Cook. |
| 5.7 | NotRun | No reviewed UE 5.7 evidence; regenerate the UHT corpus and reverify ABI, deployment identity and Cook. |
| 5.8 | Passed | Win64/x86_64 Editor Development and Game Development/Shipping UBT, Cook/Package and cold start (`D:/Evidence/RurealM505Final3`). |

`RurealReleaseTargetMatrix.ps1` also exports `Get-RurealReleaseModuleMatrix` and
`Get-RurealReleaseEngineVersionMatrix`. Their assertion helpers reject a `Passed` row
without the certified platform/architecture/version and evidence path, and reject a
`Passed` target other than the certified Win64/x86_64 Editor/Game rows. The precheck
writes both declarations into `target-support.json` as `moduleKinds` and
`engineVersions`. The assertions validate the declaration only; they do not create
evidence or promote a `NotRun` row.

Descriptor eligibility, a target file and a successful precheck are not
certification. Use `LinuxArm64` for UE's separate ARM64 Linux platform. Single
slices only: `x86_64` passes `-Architecture=x64`, `arm64` passes
`-Architecture=arm64`. Win64 and Mac place ARM64 scripts in
`Binaries/Rust/<Platform>/arm64`; all other pairs use `Binaries/Rust/<Platform>`.
`RurealReleaseTargetDeployment.ps1` re-derives each row's runtime directory,
manifest name, content-addressed library stem, UBT receipt name and binary name
from the platform/architecture/configuration before accepting a deployment, so a
path rename cannot silently reuse another target's artifact. Each module has a
`<module>.<Configuration>.<TargetType>.RurealLoad.json` and a content-addressed
`.dll`, `lib*.dylib` or `lib*.so`. UBT can keep other builds in that tree but this
fixture's receipt must name only its exact pair of Rust NonUFS dependencies.

## Precheck other targets without building

[Test-RurealTargetSupport.ps1](Test-RurealTargetSupport.ps1) is a runnable,
non-building skeleton for Client/Server and other platforms. It checks the
declared status, the host platform/architecture, the engine platform directory,
and the project's `Source/*.Target.cs` definitions. The precheck status is
`Ready`, `Blocked` or `Unsupported`; `NotRun` only appears in `declaredStatus`.
The precheck never reports `Passed`:

Before it inspects any project or engine, it validates the declaration and runs
in-memory synthetic declarations: a positive copy of every declared
Client/Server, Mac/Linux/LinuxArm64 and Editor Shipping row, plus negative
mutants (a Server row claiming the Game certification, LinuxArm64 written as
`Linux/arm64`, a missing Mac `arm64` runtime folder, a Linux library without
`lib`, a mismatched UBT architecture, a Server archive without its role suffix, a
Game row declared `Unsupported`, a dedicated server labelled as a client cold
start, and a duplicate row). The fixtures never build or launch anything.

```powershell
& '.\Plugins\Rureal\Build\Scripts\Test-RurealTargetSupport.ps1' `
    -Project '.\RurealTemplate.uproject' `
    -EngineRoot 'D:\UE_5.8\Engine' `
    -Platform Win64 -Architecture x86_64 `
    -TargetTypes Editor,Game,Client,Server `
    -OutputDirectory 'D:\Evidence\RurealTemplate-precheck-001'
```

Add `-DeclarationOnly` to print or write the declared matrix without a project
or engine. `target-support.json` records each row's `declaredStatus`,
`precheckStatus`, `runnable` flag, individual checks, per-step `cookPackage`,
`coldStart`, `coldStartKind` and their reasons. `Blocked`
means the local preconditions are absent (for example no Client target file, a
cross-platform request on a Windows host, or a missing engine platform); it does
not mean the target passed.

## Run the matrix

Use x64 PowerShell 7 on Windows with a UE 5.8 installation and the fixture's
usual Win64, Rust and plugin prerequisites. From the RurealTemplate project
root, pass the `.uproject`, the `Engine` directory that contains
`Build/BatchFiles/Build.bat`, and a new output directory outside the fixture
and engine:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64ReleaseEvidence.ps1' `
    -Project '.\RurealTemplate.uproject' `
    -EngineRoot 'D:\UE_5.8\Engine' `
    -OutputDirectory 'D:\Evidence\RurealTemplate-ubt-001'
```

The output directory must not already exist. The runner writes one log per row
(`<Platform>-<Target>-<Configuration>.log`) and leaves logs and any partial
output in place on failure. The Editor target is `<ProjectName>Editor`; the Game
target is `<ProjectName>`, derived from the `.uproject` filename. Client and
Server, when requested, use `<ProjectName>Client` and `<ProjectName>Server`. Do
not run multiple UBT jobs on the same checkout at once.

`-SourceRevision` is an optional free-form provenance stamp, for example a VCS
commit. The runner records it verbatim and does not validate it.

`-Platform` and `-Architecture` select the UBT target, not the build host.
PowerShell 7 uses the host's `Build.bat`, `Mac/Build.sh` or `Linux/Build.sh`.
The collector can request cross builds; UE, its SDK, the Rust target and linker
must actually support them. The non-building precheck is for native readiness
and does not establish availability of a cross compiler. Both project and
plugin Rust workspaces are prerequisites. `-Module` selects the single fixture
package (default `rureal_template`).

`-TargetTypes` selects the UBT targets. The default is `Editor,Game`. Add
`Client` and/or `Server` to attempt those builds once the project defines
`<ProjectName>Client.Target.cs` or `<ProjectName>Server.Target.cs`. A missing
target or a failed build is reported as that row's real status; it is never
converted to `Passed`. The declared matrix still marks Client/Server `NotRun`
until evidence is collected and reviewed.

## Clean-input provenance

Before invoking UBT, the runner checks these roots without recursing:

- project `Intermediate` and `Binaries`
- the selected project's `Plugins/Rureal/Intermediate` and `Plugins/Rureal/Binaries`

Each root is recorded with `name`, `path`, `exists`, `entryCount`, `clean`, and
an `error` when it could not be read. A root is clean when it is absent or has
no top-level entries; a file at the path or any top-level entry makes it
unclean. The report records the observations under `cleanBuild`, including
`observedAtUtc`, `inputsClean`, `roots`, and a `verified` flag. The legacy
top-level `cleanBuildVerified` mirrors `cleanBuild.verified`.

`cleanBuild.verified` requires all four clean roots, no blocked environment
checks, and a pass for every requested buildable row. Only Editor Shipping can
be `Unsupported`. It is evidence that this
invocation started from the observed roots and completed the requested matrix,
not proof that every other cache was empty. The runner does not delete project,
plugin, engine or evidence files, and it does not observe the Engine,
DerivedDataCache, Cook, Package, archive, or runtime state. For empty intermediate
and deployment directories, prepare a separate clean fixture checkout and keep
this report with that run.

## Read the report

`release-evidence.json` records the project, derived `projectName`, plugin root,
engine root, UE version, build launcher, `platform`, `architecture`, the selected
`targetTypes`, optional `sourceRevision`, the clean build provenance, the
detailed per-target rows, and three explicit status views.

`matrix` is the requested `targetType` × `Development`/`Shipping` cross product
for the requested platform. Each row records `targetType`, `platform`,
`architecture`, `configuration`, `target`, `status`, `reason`, the `evidence`
log name, the exact `buildArguments`, the `exitCode`, the `buildLogSha256`, and
the optional `sourceRevision`. `Passed` requires a zero exit code, a nonempty
hashed log, the expected schema 2 identity including target triple and UE
BuildId, a matching versioned library hash, and the exact receipt entries.
Missing prerequisites are `Blocked`; execution, deployment or capture errors
are `Failed`. Editor Shipping has no execution evidence.

`targets[].deployment` records the deployed manifest, its complete
`manifestIdentity`, library, receipt, `runtimeDependencies`, and the three
SHA-256 fields `manifestSha256`, `librarySha256`, `receiptSha256`. It is null
for unbuilt rows. A standalone `-ReviewDirectory` must be a new sibling of the
output directory. The pipeline always supplies it and captures the original
Cargo output, receipt, deployment and reflection files before building the next
row. See [M6-06 handoff](Win64ReleasePipelineEvidence.md#m6-06-handoff).

`targetMatrix` is the full declaration from
[RurealReleaseTargetMatrix.ps1](RurealReleaseTargetMatrix.ps1). It is the
reviewed certification baseline and does not change just because one run
executed a row. `matrix` records what this invocation actually did; a row can be
`Passed` in `matrix` while `targetMatrix` still says `NotRun` until the evidence
is reviewed and the declaration and roadmap are updated.

`outsideMatrix` reports every declared row this invocation did not execute. Each
entry separates historical `declaredStatus` from this run's `NotRun` or
`Unsupported`, and carries no execution evidence. This includes skipped Game
or Editor builds even when a previous Win64 run certified them.

`NotRun` is a real status, not a pass. Do not read this report as cross-platform
or all-target certification. A passing `matrix` covers only the requested
platform's UBT builds listed; it does not cover Client, Server, Mac, Linux or
Arm64 unless those rows actually ran and passed, and it does not cover Cook,
Package, archive contents, or a launched Game. Collect those rows separately
with the [Cook/Package runner](Win64CookPackageEvidence.md) and the [packaged
startup runner](Win64PackagedStartupEvidence.md).

The script exits unsuccessfully when any requested matrix row is `Failed` or
`Blocked`. An unusable output directory can prevent the report from being
written. Keep `release-evidence.json` and the per-row logs together.
