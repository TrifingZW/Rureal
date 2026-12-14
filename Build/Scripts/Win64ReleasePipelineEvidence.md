# UE 5.8 release pipeline evidence (M5-05)

[Invoke-RurealReleaseTarget.ps1](Invoke-RurealReleaseTarget.ps1) is the explicit
platform entry point. It uses the same collectors as the historical Win64
commands. [Invoke-Win64ReleasePipelineEvidence.ps1](Invoke-Win64ReleasePipelineEvidence.ps1)
remains callable with Win64/x86_64 and Game defaults. One pipeline invocation
covers one project, platform, architecture, script module and packaged role:

1. [UBT](Win64ReleaseEvidence.md) builds Editor Development and the selected
   Game, Client or Server in Development and Shipping. Editor Shipping is
   recorded as `Unsupported` without a build, log or deployment.
2. [Cook/Package](Win64CookPackageEvidence.md) uses the matching prebuilt
   target for each configuration, including its exact Rust NonUFS pair.
3. [Cold start](Win64PackagedStartupEvidence.md) runs a copy of each passing
   archive on a matching native host. The process must map the expected
   library and produce fresh entry and host receipts.

The composer checks child identities, logs, deployment hashes and prerequisite
reports. Missing or inconsistent evidence cannot produce a pass. It never
changes certification. The reviewed historical Win64/x86_64 UE 5.8 baseline is
Editor Development UBT and Game Development/Shipping UBT, Cook/Package and
cold start only. Client, Server, Mac, Linux, LinuxArm64 and Win64 arm64 remain
`NotRun` except for the unsupported Editor Shipping combination. The full
historical declaration is `targetMatrix`, separate from this run's results.

`UncookedOnly` is a plugin module kind (`RurealAsyncBlueprint`), not a UE
`TargetType`; this pipeline never builds, cooks, packages or launches it. The
precheck [`Test-RurealTargetSupport.ps1`](Test-RurealTargetSupport.ps1) records
`moduleKinds` and `engineVersions` separately. UE 5.6 and 5.7 remain `NotRun`;
only the reviewed UE 5.8 Win64/x86_64 rows are `Passed`. A precheck, a module
declaration or a target descriptor does not add evidence to this pipeline or
change `targetMatrix`.

## Reproducible clean inputs

The pipeline never deletes project, plugin, engine or evidence files. Before
running downstream rows it requires all of the following:

- The UBT runner observed the project and plugin `Intermediate` and `Binaries`
  roots as clean before building.
- Editor Development and the selected runtime build row are `Passed`, and
  the build report passed the composer's provenance checks.
- The output root is new and outside the project, plugin and engine directories.

Use a clean fixture checkout when those roots must be empty. If the observed
roots are not clean, the aggregate report marks every Cook/Package and cold-start
row `Blocked` and does not run them. The UBT runner may still be invoked to record
the dirty roots and build rows, but no downstream row is claimed.

`cleanBuild.verified` remains the UBT runner's stricter flag: it requires every
requested buildable row to pass (Editor Shipping is accepted only as
`Unsupported`) as well as clean observed roots. An isolated failure of one
runtime configuration can leave the other eligible for evidence collection,
provided the Editor build passed, all provenance checks succeeded, and inputs
were clean. In that case the overall `result` is not `Passed`.
The pipeline also forces `cleanBuild.verified` to `false` when its own provenance
checks reject the build report or the composed build status is not `Passed`; the
child-reported value remains in `cleanBuild.reportedVerified`. A build report
with a missing, duplicated, unexpected, or internally inconsistent matrix row is
rejected rather than treated as a partial pass.

## Run the pipeline

Use x64 PowerShell 7 on Windows with a UE 5.8 installation and the fixture's
usual Win64, Rust and plugin prerequisites. From the RurealTemplate project
root, pass the `.uproject`, the `Engine` directory, and a new output directory:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64ReleasePipelineEvidence.ps1' `
    -Project '.\RurealTemplate.uproject' `
    -EngineRoot 'D:\UE_5.8\Engine' `
    -OutputDirectory 'D:\Evidence\RurealTemplate-pipeline-001'
```

`-SourceRevision` is an optional free-form provenance stamp forwarded verbatim to
the UBT runner. The output directory must not already exist. Do not run multiple
UBT or UAT jobs on the same checkout at once.

## Explicit target entry

Use PowerShell 7 and the [declared pairs](Win64ReleaseEvidence.md). Pass
`-Platform`, `-Architecture` and `-TargetType` explicitly. Examples below
illustrate inputs, not evidence. `$project` is an absolute `.uproject` path,
`$engine` the UE 5.8 `Engine` directory, `$revision` the reviewed revision,
and each output variable a different new directory outside the checkout and
engine. The fixture must have the appropriate `Source/*.Target.cs`, a project
`Rust/Cargo.toml`, the Rureal plugin, a dependency-free script module with
startup probes, a UE build supporting the requested target, Rust target and
linker. Target definitions alone are insufficient. Use `-Module` when the Cargo
package differs from `rureal_template`.

```powershell
$run = './Plugins/Rureal/Build/Scripts/Invoke-RurealReleaseTarget.ps1'
# Full native pipeline: Editor Development, then Server Development and Shipping.
& $run -Project $project -EngineRoot $engine -OutputDirectory $pipelineOut `
    -Platform Linux -Architecture x86_64 -TargetType Server -SourceRevision $revision
# Separate actions do not compose or certify a clean pipeline.
& $run -Project $project -EngineRoot $engine -OutputDirectory $buildOut `
    -Platform Win64 -Architecture arm64 -TargetType Client -BuildOnly
& $run -Project $project -EngineRoot $engine -OutputDirectory $packageOut `
    -Platform Win64 -Architecture arm64 -TargetType Client -CookPackageOnly -Configuration Shipping
& $run -ProjectName RurealTemplate -OutputDirectory $startupOut `
    -Platform Win64 -Architecture arm64 -TargetType Client -Configuration Shipping `
    -PackageReport (Join-Path $packageOut 'cook-package-evidence.json')
```

`-BuildOnly` covers one role and both configurations (also accepts Editor).
`-CookPackageOnly` needs an existing matching deployment and a usable host
Editor. `-PackageReport` starts the corresponding archive on the native host;
provide the actual project name and keep the package report and adjacent archive
at their original paths. A Server row is a dedicated-server launch, not a client
cold start; the declared matrix labels it `DedicatedServer`, and Game/client
startup does not cover it. The full pipeline requests Editor on the same target
pair, so a cross toolchain without that Editor cannot complete it. Non-native
cold start is `Blocked`, not a success inferred from archive contents. Use one
clean checkout per full pipeline, and never run two jobs on the same checkout.

## M6-06 handoff

The v3 composer retains `build/release-evidence.json`. For each successful
build, `targets[].deployment` contains `manifestIdentity` (including
`ueBuildId`, `targetTriple`, `schemaHash` and `features`), `manifestSha256`,
`librarySha256`, `receiptSha256`, the source paths and `runtimeDependencies`.
The composer compares this object with a per-target capture and includes it
in `buildMatrix[].provenance.deployment`. Treat `buildStatus` as authoritative:
a failed capture can leave partial files but never a passing row.

Before the next UBT invocation, the build child freezes the receipt, manifest,
versioned library, raw reflection shards and **independent** unversioned Cargo
output in `review/<TargetType>-<Configuration>/`. The capture uses xtask's
`Intermediate/Rureal/Cargo/<Target>/<TargetType>/<Configuration>/<triple>/<profile>/`
output. It does not derive Cargo bytes from the deployed file. `Reflection/`
includes `RurealSchema.json` when published. An explicit
`RUREAL_REFLECTION_DIR` must be absolute; otherwise the target-specific corpus
is used when `Reflection/Targets` is present, or the shared corpus for the
serial legacy exporter. Hash checks cannot establish missing exporter identity.

For the [offline M6-06 reader](RurealReleaseReviewPipeline.ps1) use the full
**RurealTemplate / rureal_template, Win64/x86_64, Game** run with a nonempty
`-SourceRevision`. Keep the original directory and add the independent review
inputs described in [Interop-Alignment](../../Docs/Interop-Alignment.zh-CN.md).
The pipeline does not generate `release-review.json`, review decisions, ABI or
behavior logs, or declaration/generated/marshal evidence. Historical reports
without these deployment fields and frozen files require fresh collection.

## Packaged content probe (opt-in)

The pipeline does not request the packaged content probe by default. To request
it for both Win64 Game startup rows, supply the switch and the capture phase:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64ReleasePipelineEvidence.ps1' `
    -Project '.\RurealTemplate.uproject' `
    -EngineRoot 'D:\UE_5.8\Engine' `
    -OutputDirectory 'D:\Evidence\RurealTemplate-pipeline-probe-001' `
    -PackagedContentProbe `
    -PackagedContentProbePhase rename
```

Supply both options or neither. For each Game startup row it launches, the
pipeline generates a fresh nonzero 32-digit run ID, passes it to the
[startup runner](Win64PackagedStartupEvidence.md), and records it in the
aggregate report and in that cold-start row's provenance. A cold-start row can
be `Passed` only when the requested probe reported `Passed` with the matching
run ID, phase, and receipt file. If the probe was not requested, the composed
`contentProbe` stays `NotRun` and a child that reports any other probe state is
treated as a provenance mismatch.

The pipeline does not build the probe fixture, select capture inputs, or Cook the
archive for a phase. Build and Cook the same capture phase before invoking it.

## Output layout

The pipeline creates this layout under the new output root:

```text
release-pipeline-evidence.json
logs/
  build.log
  cook-package-Development.log
  cook-package-Shipping.log
  cold-start-Development.log
  cold-start-Shipping.log
review/
  Editor-Development/
  <TargetType>-Development/
  <TargetType>-Shipping/
    Binaries/<Platform>/<receipt>
    Binaries/Rust/<platform layout>/<manifest and versioned library>
    Reflection/
    release/<Cargo library>
build/
  release-evidence.json
  <Platform>-<Target>-<Configuration>.log
cook-package/
  Development/
    cook-package-evidence.json
    uat.log
    stage/
    archive/
  Shipping/
    ...
startup/
  Development/
    startup-evidence.json
    ...
  Shipping/
    ...
```

Child runners keep their own layouts and failure behavior. The pipeline leaves
their reports, logs, archives and startup copies in place, including on failure.
It writes the aggregate report after the child invocations, including when rows
are `Blocked` or `Failed`.

## Read the aggregate report

`release-pipeline-evidence.json` records:

- `schemaVersion` (currently 3), `generatedAtUtc`, `project`, `projectName`,
  `pluginRoot`, `engineRoot`, `engineVersion`, `buildLauncher`,
  `outputDirectory`, `sourceRevision`, `configurations`, `platform`,
  `architecture`, and `targetMatrix` (the full declaration).
- `provenance` with the build report path and SHA-256, the clean-input
  observation, and the content-probe request, phase and generated run IDs.
- `cleanBuild` with `status`, `reason`, `inputsClean`, `verified`,
  `reportedVerified`, `observedAtUtc`, the child `report` path and SHA-256, the
  observed `roots`, `provenanceProblems`, plus a top-level `cleanBuildVerified`
  alias for `cleanBuild.verified`.
- `buildMatrix`, one explicit row for each Editor and selected runtime target
  in Development/Shipping. Each row carries its status, reason, log path, and a
  `provenance` object with the report path and SHA-256, source revision, build
  arguments, exit code, log SHA-256, clean-input observation, and verification
  problems.
- `rows`, one explicit row for each runtime configuration and step:
  `cookPackage` and `coldStart` for Development and Shipping.
- `outsideScope`, with `NotRun` for omitted combinations even if previously
  certified, `Unsupported` for Editor Shipping, and an explicit Editor
  Cook/Package and cold-start exclusion. `declaredStatus` is historical only.
- `result` and `reason`.

Every Cook/Package and cold-start row carries `status`, `reason`, `report` and
`log`. Each row also carries a `provenance` object with the child report SHA-256,
its reported status and verification problems. A Cook/Package row adds the UAT
launcher, arguments, exit code, UAT log SHA-256, archive directory, manifest
identity, and the executable/manifest/DLL digests. A cold-start row adds the
Cook/Package report path and SHA-256, package-report verification flag, manifest
identity, copied artifact digests, loaded DLL path, raw receipt hashes, and
optional content-probe run ID, phase, status, receipt and receipt SHA-256.
Cold-start rows also keep the child report's `contentProbe` status in the
row-level `contentProbe` field.

The pipeline validates child evidence before composing a status. A `Passed`
build or Cook/Package report must identify the requested project, engine, target,
platform and configuration, carry the expected digests, and agree with the
prerequisite row. A `Passed` cold-start report must additionally name the exact
Cook/Package report and SHA-256 it was launched from, show `packageReportVerified`,
match the Cook/Package executable, manifest and DLL digests, contain the fresh
entry and host receipts, and (when requested) carry the matching content-probe
run ID, phase and receipt. A mismatch makes the row `Failed`, even when the child
report claimed `Passed`.

Statuses are:

- `Passed`: the child action ran and met its own evidence requirements plus the
  pipeline provenance checks.
- `Failed`: the child action ran, or its evidence was present, but it did not
  meet the evidence requirements, including a provenance or digest mismatch.
- `Blocked`: a prerequisite or prior row did not pass, so the action was not run.
- `Unsupported`: the engine does not support Editor Shipping.
- `NotRun`: the row is outside this pipeline's scope.

`result` is `Passed` only when the clean build is `Passed` and every
Cook/Package and cold-start row is `Passed`. It is `Failed` when the clean build
or any executed row failed, or when any row has an unrecognized or inconsistent
status. Otherwise it is `Blocked` (including `Unsupported` and `NotRun` rows).
The script exits unsuccessfully unless `result` is `Passed`.

## Limits

Keep the aggregate report beside the child reports and logs. A pipeline pass
covers only the requested pair, Editor build and selected packaged role. It
does not clean or authenticate inputs, cover Editor Cook/Package or Editor
cold start, other roles, platforms, architectures, engine versions, network
behavior or graceful shutdown. `outsideScope` is not a pass list. When the
packaged content probe is requested for Game,
a cold-start pass also covers the probe's own queries for the selected phase; the
pipeline still does not build the probe fixture, select capture inputs, or prove
that the Cook archive contains the expected retired or replacement packages.
`cleanBuild.verified` does not cover the Engine, DerivedDataCache, Cook, Package,
archive or runtime state. The child runners' own limits and report fields still
apply.
