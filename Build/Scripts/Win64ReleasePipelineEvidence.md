# Win64 release pipeline evidence orchestration (M5-05)

[Invoke-Win64ReleasePipelineEvidence.ps1](Invoke-Win64ReleasePipelineEvidence.ps1)
composes the existing Win64 runners for one reproducible clean-input release
run on UE 5.8:

1. [Win64 UBT release evidence](Win64ReleaseEvidence.md) for the Editor and Game
   targets in Development and Shipping.
2. [Win64 Game Cook/Package evidence](Win64CookPackageEvidence.md) for the Game
   target in Development and Shipping.
3. [Win64 packaged Game startup evidence](Win64PackagedStartupEvidence.md) for
   each passing Game Cook/Package row, linked through its
   `cook-package-evidence.json`.

It adds orchestration and an aggregate report only. It does not clean, build,
cook or launch anything itself, and it does not extend the claims of the child
reports. The aggregate report records explicit per-row provenance and composes
Game Development/Shipping startup fail-closed: a child report that is missing,
does not identify the requested row, does not match its report digest, or does
not agree with its Cook/Package input becomes `Failed` rather than `Passed`.

Only Win64 / UE 5.8 / x86_64 Editor Development and Game Development/Shipping
are certified. Editor Shipping is `Unsupported`. Client, Server, Mac, Linux and
Arm64 are `NotRun` unless a later evidence run actually exercises them. The
pipeline includes the full declaration from `RurealReleaseTargetMatrix.ps1` in
`targetMatrix` and derives `outsideScope` from it instead of from hard-coded
labels.

## Reproducible clean inputs

The pipeline never deletes project, plugin, engine or evidence files. Before
running downstream rows it requires all of the following:

- The UBT runner observed the project and plugin `Intermediate` and `Binaries`
  roots as clean before building.
- The matching `<Platform>` Game build row is `Passed`.
- The output root is new and outside the project, plugin and engine directories.

Use a clean fixture checkout when those roots must be empty. If the observed
roots are not clean, the aggregate report marks every Cook/Package and cold-start
row `Blocked` and does not run them. The UBT runner may still be invoked to record
the dirty roots and build rows, but no downstream row is claimed.

`cleanBuild.verified` remains the UBT runner's stricter flag: it requires every
requested Editor/Game Development/Shipping row to pass (Editor Shipping is
accepted only as `Unsupported`) as well as clean observed roots. A pipeline can
therefore have `cleanBuild.verified: false` while still collecting a Cook/Package
row for a Game configuration whose build row passed and whose observed inputs were
clean. In that case the overall `result` is not `Passed`.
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

`-Platform` and `-Architecture` default to `Win64` and `x86_64`. The composed
Cook/Package and cold-start child runners only read a Win64/x86_64 archive, so
any other pair keeps those rows `Unsupported` with an explicit reason and does
not launch them. The build matrix itself records the requested identity; this
pipeline does not implement a full platform port.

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
- `buildMatrix`, one explicit row for each Editor/Game Development/Shipping
  combination. Each row carries its status, reason, log path, and a
  `provenance` object with the report path and SHA-256, source revision, build
  arguments, exit code, log SHA-256, clean-input observation, and verification
  problems.
- `rows`, one explicit row for each Game configuration and step:
  `cookPackage` and `coldStart` for Development and Shipping.
- `outsideScope`, with the declared `NotRun`/`Unsupported` entries for Client,
  Server, Mac, Linux, Arm64 and Editor Cook/Package/cold-start that this run did
  not execute. Each entry keeps its declared status and reason.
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
- `Unsupported`: the composed child runners do not implement the requested target
  identity (for example a non-Win64/x86_64 Cook/Package or cold start).
- `NotRun`: the row is outside this pipeline's scope.

`result` is `Passed` only when the clean build is `Passed` and every
Cook/Package and cold-start row is `Passed`. It is `Failed` when the clean build
or any executed row failed, or when any row has an unrecognized or inconsistent
status. Otherwise it is `Blocked` (including `Unsupported` and `NotRun` rows).
The script exits unsuccessfully unless `result` is `Passed`.

## Limits

Keep the aggregate report beside the child reports and logs. A pipeline pass
covers only this Win64 / UE 5.8 / x86_64 Editor/Game UBT matrix, the two Win64
Game Cook/Package rows, and the startup of those two archives. It does not clean
or authenticate inputs, cover Client, Server, Mac, Linux, Arm64, Editor
Cook/Package or Editor cold start, other engine versions, content or network
behavior, or graceful shutdown. `outsideScope` records the unexecuted rows with
their declared `NotRun`/`Unsupported` status; it is not a pass list and must not
be read as cross-platform support. When the packaged content probe is requested,
a cold-start pass also covers the probe's own queries for the selected phase; the
pipeline still does not build the probe fixture, select capture inputs, or prove
that the Cook archive contains the expected retired or replacement packages.
`cleanBuild.verified` does not cover the Engine, DerivedDataCache, Cook, Package,
archive or runtime state. The child runners' own limits and report fields still
apply.
