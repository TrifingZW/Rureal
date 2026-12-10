# Win64 packaged Game startup evidence (M5-05)

[Invoke-Win64PackagedStartupEvidence.ps1](Invoke-Win64PackagedStartupEvidence.ps1)
collects startup evidence for one already packaged UE 5.8 RurealTemplate Win64
Game. It is a companion to the [UBT runner](Invoke-Win64ReleaseEvidence.ps1),
not a replacement for it. It does not run UBT, UAT, Cook, or Package. It
requests the packaged content probe only when both
`-PackagedContentProbeRunId` and `-PackagedContentProbePhase` are supplied, and
it never builds the probe fixture. A supplied archive is an input, not
evidence that any of those steps passed. Use a trusted report and archive.

## Start from a Cook/Package report

From the RurealTemplate project root, in x64 PowerShell 7 on Windows:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64PackagedStartupEvidence.ps1' `
    -PackageReport 'D:\Evidence\RurealTemplate-Shipping-package-001\cook-package-evidence.json' `
    -Configuration Shipping `
    -OutputDirectory 'D:\Evidence\RurealTemplate-Shipping-startup-001'
```

Use a passing report from the [Cook/Package runner](Win64CookPackageEvidence.md)
for the same Win64 Game configuration. Keep the report and its adjacent
`archive/Windows` at their original paths. Before launch, the runner verifies
that the report names that archive, that the copied executable, manifest and
DLL paths correspond to the reported paths, and that all three files match
their reported SHA-256 digests. It also compares every `.pak`, `.utoc`, and
`.ucas` file under the copied `RurealTemplate/Content/Paks` subtree, including
subdirectories, by archive-relative path and SHA-256. Missing, renamed, changed,
empty, or extra files with those extensions in that subtree block launch.
Reports without the required digests or `pakInventory` cannot be used in report
mode. A legacy report without `ioStoreInventory` can still be used if the copy
contains no `.utoc` or `.ucas` files in that subtree. If it does, recollect
Cook/Package evidence or use the archive directly for unlinked startup.

## Start from an archive directly

Use `-ArchiveDirectory` instead of `-PackageReport` to collect startup evidence
without linking it to a package report:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64PackagedStartupEvidence.ps1' `
    -ArchiveDirectory 'D:\Archives\RurealTemplateShipping\Windows' `
    -Configuration Shipping `
    -OutputDirectory 'D:\Evidence\RurealTemplate-Shipping-startup-001'
```

Pass the unpacked `Windows` directory that directly contains the
`RurealTemplate` subdirectory, not the archive's parent or its top-level
bootstrap executable. Use `-Configuration Development` for a Development
archive and a different new output directory. The runner expects the standard
inner Game executable (`RurealTemplate.exe` or
`RurealTemplate-Win64-Shipping.exe`) and staged `Content/Paks` directory. It
accepts a single schema 2 `rureal_template` load manifest, either with the
configuration-specific filename or the older unsuffixed filename. In both
input modes its declared identity must match the requested Win64 x86_64 Game
row and Cargo profile (`debug` for Development, `release` for Shipping).

The output directory must not already exist or be inside the source archive.
Allow space for a full copy. The runner leaves the source archive untouched,
rejects reparse points in the copied tree and in the archive/output paths,
and copies everything except `RurealTemplate/Saved`. It starts the copied
inner Game executable with `-nullrhi -unattended -nosplash`, a fresh absolute
log path, and `-userdir` pointing at the new output directory's `user` subdirectory.
UE 5.8 can otherwise put `ProjectSavedDir()` in the Windows user profile for
installed builds, including desktop Shipping. The host receipt uses that UE
path; the Rust entry receipt instead uses `ProjectDir()/Saved` under the copy.
Neither location is inherited from a previous run. Close other instances of the
fixture and do not modify
either tree while collecting evidence. `-TimeoutSeconds` bounds startup
observation (default 90 seconds); copying the archive is not timed. The
runner stops only the Game process it launched if it is still running and
retains the copy and receipts, including on failure.

## Request the packaged content probe

The archive can include a Rust fixture built with `RUREAL_CONTENT_PROBE_CAPTURE`
for one capture phase. To exercise it, pass a fresh run ID and the phase the
fixture was built for:

```powershell
$RunId = [guid]::NewGuid().ToString('N')
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64PackagedStartupEvidence.ps1' `
    -PackageReport 'D:\Evidence\RurealTemplate-Shipping-package-001\cook-package-evidence.json' `
    -Configuration Shipping `
    -OutputDirectory 'D:\Evidence\RurealTemplate-Shipping-probe-001' `
    -PackagedContentProbeRunId $RunId `
    -PackagedContentProbePhase rename
```

Supply both options or neither. The run ID must be 32 lowercase hexadecimal
digits and nonzero, and each run needs a new ID. The runner adds
`-RurealPackagedContentProbe=<run ID>` to the Game command line and requires a
fresh `user/Saved/Rureal/PackagedContentProbe/<run ID>.txt` receipt. The
receipt must contain the exact `PASS:` line for the requested phase; a `FAIL:`
line, another phase's `PASS:`, a missing receipt, or a timeout fails the
invocation. Omitting both options leaves `contentProbe` as `NotRun`.

The probe runs only in a cooked Game process. This runner does not build,
select, or verify the capture inputs; build the fixture and Cook the archive
for the same phase before collecting this evidence.

## Reading the result

`startup-evidence.json` records the configuration, manifest identity, manifest
and DLL SHA-256 digests, executable, launch arguments, PID, observed DLL path,
and paths to the raw receipts and optional `game.log` relative to the output
directory. In report mode, `packageReport` and `packageReportSha256` identify
the input report path and exact report bytes. The runner also records the copied
executable's `executableSha256` and records the matched `pakInventory` and
`ioStoreInventory` arrays. It also records `contentProbe`, `contentProbeRunId`,
`contentProbePhase` and, when present, `contentProbeReceipt`. `contentProbe` is
`NotRun` when neither probe option is supplied and `Blocked` before launch if
the request is invalid or prelaunch checks fail. An empty `ioStoreInventory` in
verified report mode means no `.utoc` or `.ucas` files were found in the covered
subtree.
`packageReportVerified: true` means these prelaunch comparisons matched, not
that startup passed. It stays `false` in direct archive mode, which does not
require or compare a package inventory. These checks do not authenticate the
report, cover other files in the archive, validate IoStore pairing or format,
or prove that the Game loaded or queried any inventoried content.

A forced stop is recorded separately from a natural process exit. `Blocked`
means prelaunch validation failed; `Failed` means the launch or observation
did not meet the evidence requirements or the process could not be stopped.
Both are unsuccessful invocations. An unusable output directory can prevent
a report from being written.

A `Passed` startup requires all of the following:

- The staged DLL matches the SHA-256 in the selected manifest, and the actual
  Game process has that exact DLL path loaded. The host filters identified
  manifests by the executable's configuration and target type; the runner
  does not infer either from an archive name or require UE logging in Shipping.
- Fresh `archive/RurealTemplate/Saved/RurealLoadProbe.txt` shows the fixture
  Rust entry ran on UE 5.8. This receipt does not identify a DLL path by itself.
- Fresh `user/Saved/Rureal/Startup.txt` reaches engine-loop initialization,
  reports the single `rureal_template` module and a batch of
  three classes with zero failures, and contains no failed registration batch.
  `pending=3` is the number attempted in that batch, not the number left over.
- If the probe was requested, `user/Saved/Rureal/PackagedContentProbe/<run ID>.txt`
  contains exactly the expected `PASS:` line for `-PackagedContentProbePhase`.

A staged file, log, or zero exit code alone is not a pass. A pass covers only
startup of the supplied Game archive and, when requested, the packaged content
probe's own queries, not clean build provenance, Cook/Package, other asset
queries, graceful shutdown, Editor, other targets, or other platforms.
`buildStatus` and `cookPackage` remain `NotRun`, and `contentProbe` remains
`NotRun` when neither probe option is supplied. Keep this report alongside,
not in place of, the UBT matrix and any separately collected packaging evidence.
The [release pipeline runner](Win64ReleasePipelineEvidence.md) composes the UBT
matrix, Cook/Package and this startup runner for Development and Shipping.
