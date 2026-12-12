# UE 5.8 Cook/Package evidence (M5-05)

[Invoke-Win64CookPackageEvidence.ps1](Invoke-Win64CookPackageEvidence.ps1)
keeps the Win64/x86_64 Game defaults. The [platform entry](Invoke-RurealReleaseTarget.ps1)
selects this collector with `-CookPackageOnly`. Use `-Platform`, `-Architecture`,
`-TargetType`, `-Configuration` and optionally `-Module` for the **same prebuilt
row**. Supply a host Editor capable of cooking the requested platform. This
collector runs `BuildCookRun -cook -allmaps -nobuild -stage -pak -archive` via
the host's `RunUAT.bat` or `RunUAT.sh`; it never launches the packaged process.

| TargetType | UAT arguments in addition to `-target` and `-platform` | Archive suffix |
| --- | --- | --- |
| Game | `-clientconfig`, `-clientarchitecture` | none |
| Client | `-client`, `-clientconfig`, `-clientarchitecture` | `Client` |
| Server | `-server -noclient`, `-serverplatform`, `-serverconfig`, `-serverarchitecture` | `Server` |

The archive base name is `Windows`, `Mac`, `Linux` or `LinuxArm64`. For
example, the Server archive for Linux ARM64 is `archive/LinuxArm64Server`.
The project directory still uses the `.uproject` basename, not the role
suffix. The Mac collector expects a single runnable root `.app` with the
project under `Contents/UE`. These are collector conventions, not evidence
of a working SDK, signing setup or certified target.

## Run a package row

Use x64 PowerShell 7 on Windows, with a UE 5.8 installation and the fixture's
usual Win64, Rust and plugin prerequisites. From the RurealTemplate project
root, pass the `Engine` directory that contains `Build/BatchFiles/RunUAT.bat`:

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64CookPackageEvidence.ps1' `
    -Project '.\RurealTemplate.uproject' `
    -EngineRoot 'D:\UE_5.8\Engine' `
    -Configuration Shipping `
    -OutputDirectory 'D:\Evidence\RurealTemplate-Shipping-package-001'
```

Run again with `-Configuration Development` and a different new output
directory for the other row. The output directory must not exist. Use a
location outside the fixture checkout and the engine, with enough space for
both staging and archiving. Do not run multiple UAT jobs on the same checkout
at once. The runner directs UAT to fresh `stage` and `archive` paths and leaves
logs and any partial output in place on failure. It does not request a clean
build or remove existing project, engine or evidence files. UAT still uses and
updates its normal project build and cook locations. For evidence from empty
intermediate and deployment directories, prepare a separate clean fixture
checkout and record that provenance independently.

The runner does not modify the project descriptor or disable plugins. If a
plugin blocks Cook or Package, keep the failure report and log. Any separate
fixture changes used for a rerun should be recorded with that run's evidence.

## Read the report

Keep `cook-package-evidence.json`, `uat.log` and the archive together. The
report records the UE version, exact UAT invocation, exit code, and checked
archive metadata. `Blocked` means UAT did not run because a prerequisite was
not met; `Failed` means invocation or archive checks failed. Both make the
script exit unsuccessfully. An unusable output directory can prevent report
creation.

`cookPackage: Passed` requires a zero UAT exit code, a nonempty captured log,
the selected inner executable and nonempty `.pak` output. Before UAT, the
collector records `buildDeployment` from the project receipt and on-disk
Rust files. It requires a single dependency-free script with exactly two
Rust `NonUFS` dependencies. The archive's `Binaries/Rust` tree must contain
only its configuration/role-specific schema 2 manifest and versioned library.
The manifest must match the target name, type, configuration, platform,
architecture, Rust triple, UE BuildId, module, profile and schema hash. Both
archived hashes must equal the original deployment. The report records the
absolute `archiveDirectory` on pass, plus `executableSha256`, `manifestSha256`
and `librarySha256` for the archived files.
The `executable`, `manifest`, `library` and `pakFiles` paths remain relative to
the evidence output directory. The `pakInventory` and `ioStoreInventory` arrays
record every `.pak` file and every IoStore `.utoc` or `.ucas` file, respectively,
under the archived project's `Content/Paks`, including subdirectories. Each
inventoried file must be nonempty and is recorded as `{path, sha256}`. Both
arrays use `/`-separated paths relative to the selected archive, sorted in ordinal order.
The runner still requires at least one `.pak` file and does not change UAT's
packaging options to force IoStore. `ioStoreInventory` is empty when no IoStore
files are present in that subtree. This checks file presence and bytes, not
IoStore pairing or validity, the rest of the archive, or what the Game loads.

## Collect startup separately

After a package pass, give the [packaged startup runner](Win64PackagedStartupEvidence.md)
the `cook-package-evidence.json` file, the same configuration, and another new
output directory. Keep the report and archive at their original paths: report
mode checks that the recorded archive path matches the adjacent target archive.
For a non-default target, also pass `-ProjectName`, `-TargetType`, `-Platform`,
`-Architecture` and `-Module` to the startup collector.

```powershell
& '.\Plugins\Rureal\Build\Scripts\Invoke-Win64PackagedStartupEvidence.ps1' `
    -PackageReport 'D:\Evidence\RurealTemplate-Shipping-package-001\cook-package-evidence.json' `
    -Configuration Shipping `
    -OutputDirectory 'D:\Evidence\RurealTemplate-Shipping-startup-001'
```

Keep `startup-evidence.json` and its receipts beside the package report. The
startup runner compares the copied inner executable, manifest, DLL and content
inventories against the report before launching, then observes the loaded DLL
and fresh receipts. The comparison does not authenticate the report. Reports
without the required digests or `pakInventory` cannot be used in report mode.
A legacy report without `ioStoreInventory` is accepted only if the copied
`Content/Paks` subtree has no `.utoc` or `.ucas` files. Otherwise recollect
Cook/Package evidence or use `-ArchiveDirectory` for startup without report
linkage. The startup runner's `buildStatus` and `cookPackage` remain `NotRun`.
It can request the packaged content probe for an archive built for a capture
phase by passing `-PackagedContentProbeRunId` and `-PackagedContentProbePhase`;
see [its doc](Win64PackagedStartupEvidence.md). Conversely, the package report
leaves `coldStart`, `contentProbe` and the standalone `ubtMatrix` as `NotRun`,
and `cleanBuildVerified` as `false`. Keep separate evidence from the [UBT
runner](Invoke-Win64ReleaseEvidence.ps1) where those checks are required.
The [release pipeline runner](Win64ReleasePipelineEvidence.md) invokes this
collector for both configurations of one selected role. Editor packaging is
out of scope. Client, Server, Mac, Linux and ARM64 are unverified; adding an
entry point does not change their declared `NotRun` status.
