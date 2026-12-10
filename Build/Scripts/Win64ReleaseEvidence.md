# Win64 UBT release evidence (M5-05)

[Invoke-Win64ReleaseEvidence.ps1](Invoke-Win64ReleaseEvidence.ps1) collects a
Win64 UBT build matrix for a UE 5.8 project on Windows. It builds the requested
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
| Win64 | x86_64 | Client | Development/Shipping | NotRun | No Client target or evidence exists yet |
| Win64 | x86_64 | Server | Development/Shipping | NotRun | No Server target or evidence exists yet |
| Win64 | arm64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | Arm64 was not built or launched |
| Mac | arm64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | Mac was not built or launched |
| Linux | x86_64 | Editor/Game/Client/Server | Development/Shipping | NotRun (Editor Shipping: Unsupported) | Linux was not built or launched |

`NotRun` is a real status, not a pass. `Unsupported` means the current engine or
toolchain cannot produce the row. Do not promote a row to `Passed` without
collected build, Cook/Package and cold-start evidence. The plugin descriptor
declares `SupportedTargetPlatforms: ["Win64"]`; the Mac and Linux staging
branches in `Rureal.Build.cs` and the descriptor's `PostBuildSteps` remain as
scaffolding but are not enabled or certified until the matrix says so.

## Precheck other targets without building

[Test-RurealTargetSupport.ps1](Test-RurealTargetSupport.ps1) is a runnable,
non-building skeleton for Client/Server and other platforms. It checks the
declared status, the host platform/architecture, the engine platform directory,
and the project's `Source/*.Target.cs` definitions. The precheck status is
`Ready`, `Blocked` or `Unsupported`; `NotRun` only appears in `declaredStatus`.
The precheck never reports `Passed`:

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
`precheckStatus`, `runnable` flag, individual checks and reason. `Blocked`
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

`-Platform` and `-Architecture` record the target identity; the default
`Win64`/`x86_64` is the only pair this runner executes. Any other pair is
reported as `Blocked` with an explicit reason instead of being guessed. The UBT
arguments carry `$Platform`; the report records `$Architecture` so a future
platform port can wire the matching toolchain and UBT architecture argument.

`-TargetTypes` selects the UBT targets. The default is `Editor,Game`. Add
`Client` and/or `Server` to attempt those builds once the project defines
`<ProjectName>Client.Target.cs` or `<ProjectName>Server.Target.cs`. A missing
target or a failed build is reported as that row's real status; it is never
converted to `Passed`. The declared matrix still marks Client/Server `NotRun`
until evidence is collected and reviewed.

## Clean-input provenance

Before invoking UBT, the runner checks these roots without recursing:

- project `Intermediate` and `Binaries`
- plugin `Intermediate` and `Binaries` when `Rureal.uplugin` is present at the
  plugin root inferred from this script's location

Each root is recorded with `name`, `path`, `exists`, `entryCount`, `clean`, and
an `error` when it could not be read. A root is clean when it is absent or has
no top-level entries; a file at the path or any top-level entry makes it
unclean. The report records the observations under `cleanBuild`, including
`observedAtUtc`, `inputsClean`, `roots`, and a `verified` flag. The legacy
top-level `cleanBuildVerified` mirrors `cleanBuild.verified`.

`cleanBuild.verified` is `true` only when every observed root was clean, the
environment checks were not blocked, and all requested matrix rows passed or were
`Unsupported`/`NotRun` by declaration. It is therefore evidence that this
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
the optional `sourceRevision`. A row is `Passed` when `Build.bat` exits zero and
a nonempty log was captured; `Failed` when the invocation or log capture fails;
`Blocked` when an environment check (Windows host, project file, UBT launcher,
UE 5.8, or a non-Win64/x86_64 request) fails before any build; `Unsupported`
for Editor Shipping. `targets` carries the same rows with the exact
`buildArguments`, exit code, `buildLog`, and `buildLogSha256`.

`targetMatrix` is the full declaration from
[RurealReleaseTargetMatrix.ps1](RurealReleaseTargetMatrix.ps1). It is the
reviewed certification baseline and does not change just because one run
executed a row. `matrix` records what this invocation actually did; a row can be
`Passed` in `matrix` while `targetMatrix` still says `NotRun` until the evidence
is reviewed and the declaration and roadmap are updated.

`outsideMatrix` reports every declared row this invocation did not execute. Each
entry names its `dimension` (`TargetType`, `Platform`, or `Architecture`), keeps
the declared `status` (`NotRun` or `Unsupported`), and carries no evidence:

- `Client` and `Server` target types on Win64/x86_64
- `Mac` and `Linux` platforms
- `Arm64` architecture on Win64 and Mac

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
