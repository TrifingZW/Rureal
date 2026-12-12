#Requires -Version 7.0
<#
.SYNOPSIS
    Collects M5-05 cold-start evidence for a native UE 5.8 Game, Client or Server archive.
.DESCRIPTION
    Supply a passing Cook/Package report or the unpacked Windows archive directory,
    plus a new output directory outside the archive. The game runs from a copy with
    no inherited project Saved directory and an isolated Unreal user directory.
    This runner does not build, cook, or package anything.
#>
[CmdletBinding(DefaultParameterSetName = 'Archive', PositionalBinding = $false)]
param(
    [Parameter(Mandatory, Position = 0, ParameterSetName = 'Archive')] [string] $ArchiveDirectory,
    [Parameter(Mandatory, ParameterSetName = 'PackageReport')] [string] $PackageReport,
    [Parameter(Mandatory, Position = 1)] [ValidateSet('Development', 'Shipping')] [string] $Configuration,
    [Parameter(Mandatory, Position = 2)] [string] $OutputDirectory,
    [Parameter(Position = 3)] [ValidateRange(1, 600)] [int] $TimeoutSeconds = 90,
    [Parameter()] [string] $PackagedContentProbeRunId,
    [Parameter()] [ValidateSet('baseline', 'rename', 'delete')] [string] $PackagedContentProbePhase,
    [ValidateSet('Win64', 'Mac', 'Linux', 'LinuxArm64')] [string] $Platform = 'Win64',
    [ValidateSet('x86_64', 'arm64')] [string] $Architecture = 'x86_64',
    [ValidateSet('Game', 'Client', 'Server')] [string] $TargetType = 'Game',
    [string] $ProjectName = 'RurealTemplate',
    [string] $Module = 'rureal_template'
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseTargetDeployment.ps1')
$Spec = Get-RurealReleaseTarget $ProjectName $Platform $Architecture $TargetType $Configuration $Module
$Configuration = $Spec.configuration
$ReleaseHost = Get-RurealReleaseHost

function Get-LoadedReleaseLibrary([Diagnostics.Process] $Running, [string] $Expected) {
    # Observe this launch only. A directory entry or a log mentioning a path is not a mapping.
    if ($IsWindows) {
        foreach ($Image in $Running.Modules) {
            if ($Image.FileName -eq $Expected) { return $Image.FileName }
        }
    } elseif ($IsLinux) {
        foreach ($Line in [IO.File]::ReadLines("/proc/$($Running.Id)/maps")) {
            if ($Line -cmatch '^\S+\s+..x.\s+\S+\s+\S+\s+\d+\s+(/.*)$' -and $Matches[1] -ceq $Expected) {
                return $Matches[1]
            }
        }
    } elseif ($IsMacOS) {
        $Images = @(& /usr/sbin/lsof -nP -a -p $Running.Id -d txt -Fn 2>$null)
        if ($LASTEXITCODE -eq 0 -and "n$Expected" -cin $Images) { return $Expected }
    }
    return $null
}

function Resolve-FileSystemPath([string] $Path) {
    $Provider = $null
    $Drive = $null
    $Resolved = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
        $Path, [ref] $Provider, [ref] $Drive)
    if ($Provider.Name -ne 'FileSystem') {
        throw "Expected a filesystem path: $Path"
    }
    return [IO.Path]::TrimEndingDirectorySeparator($Resolved)
}

function Assert-NoReparseAncestor([string] $Path) {
    for ($Directory = [IO.DirectoryInfo]::new($Path); $null -ne $Directory; $Directory = $Directory.Parent) {
        if ($Directory.Exists -and ($Directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Reparse points are not supported in evidence or archive paths: $($Directory.FullName)"
        }
    }
}

function Copy-ArchiveTree([string] $Source, [string] $Destination, [string] $ExcludedDirectory) {
    $null = [IO.Directory]::CreateDirectory($Destination)
    foreach ($Item in Get-ChildItem -LiteralPath $Source -Force) {
        if ($Item.PSIsContainer -and $Item.FullName -eq $ExcludedDirectory) {
            continue
        }
        if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Archive contains a reparse point: $($Item.FullName)"
        }
        $DestinationPath = Join-Path $Destination $Item.Name
        if ($Item.PSIsContainer) {
            Copy-ArchiveTree $Item.FullName $DestinationPath $ExcludedDirectory
        } else {
            [IO.File]::Copy($Item.FullName, $DestinationPath)
        }
    }
}

function Read-Probe([string] $Path) {
    # The game can still be writing a receipt when the collector polls it.
    try {
        return [IO.File]::ReadAllText($Path)
    } catch [IO.IOException] {
        return ''
    }
}

if ($PSCmdlet.ParameterSetName -eq 'PackageReport') {
    $PackageReport = Resolve-FileSystemPath $PackageReport
    $PackageDirectory = [IO.Path]::GetDirectoryName($PackageReport)
    # Derive the source from the runner's fixed output layout, not from JSON paths.
    $ArchiveDirectory = Join-Path (Join-Path $PackageDirectory 'archive') $Spec.archiveName
} else {
    $ArchiveDirectory = Resolve-FileSystemPath $ArchiveDirectory
}
$OutputDirectory = Resolve-FileSystemPath $OutputDirectory
$ArchivePrefix = [IO.Path]::Join($ArchiveDirectory, '')
if (-not $ArchivePrefix.EndsWith([IO.Path]::DirectorySeparatorChar)) {
    $ArchivePrefix += [IO.Path]::DirectorySeparatorChar
}
if ($OutputDirectory -eq $ArchiveDirectory -or
    $OutputDirectory.StartsWith($ArchivePrefix, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'OutputDirectory must be outside ArchiveDirectory.'
}
Assert-NoReparseAncestor $ArchiveDirectory
Assert-NoReparseAncestor $OutputDirectory
if (Test-Path -LiteralPath $OutputDirectory) {
    throw "OutputDirectory already exists: $OutputDirectory"
}
$null = [IO.Directory]::CreateDirectory($OutputDirectory)

$WorkingArchive = Join-Path $OutputDirectory 'archive'
$EntryProbe = $null
$EscapedModule = [regex]::Escape($Module)
# The fixture uses ProjectDir()/Saved; the host uses ProjectSavedDir(), which
# otherwise defaults to the user profile for an installed build (including Shipping).
$UserDirectory = Join-Path $OutputDirectory 'user'
$StartupProbe = Join-Path $UserDirectory 'Saved/Rureal/Startup.txt'
$LogPath = Join-Path $OutputDirectory 'game.log'
$Arguments = '-nullrhi -unattended -nosplash -userdir="{0}" -abslog="{1}"' -f $UserDirectory, $LogPath
$ContentProbeReceipt = $null
$ContentProbeRequested = [bool] ($PackagedContentProbeRunId -or $PackagedContentProbePhase)
$ReportPath = Join-Path $OutputDirectory 'startup-evidence.json'
$Report = [ordered] @{
    archiveDirectory = $ArchiveDirectory
    target = $Spec.target
    targetType = $Spec.targetType
    platform = $Spec.platform
    architecture = $Spec.architecture
    targetTriple = $Spec.targetTriple
    module = $Module
    projectName = $ProjectName
    configuration = $Configuration
    buildStatus = 'NotRun'
    cookPackage = 'NotRun'
    packageReport = $PackageReport
    packageReportSha256 = $null
    packageReportVerified = $false
    coldStart = 'Blocked'
    reason = $null
    contentProbe = if ($ContentProbeRequested) { 'Blocked' } else { 'NotRun' }
    contentProbeRunId = $PackagedContentProbeRunId
    contentProbePhase = $PackagedContentProbePhase
    contentProbeReceipt = $null
    timeoutSeconds = $TimeoutSeconds
    manifest = $null
    manifestSha256 = $null
    manifestIdentity = $null
    library = $null
    librarySha256 = $null
    executable = $null
    executableSha256 = $null
    pakInventory = @()
    ioStoreInventory = @()
    launchArguments = $Arguments
    processId = $null
    processExitCode = $null
    stoppedByRunner = $false
    loadedLibraryPath = $null
    entryProbe = $null
    hostStartup = $null
    gameLog = $null
}

$Process = $null
try {
    if ($ReleaseHost.targetPlatform -ne $Platform -or $ReleaseHost.architecture -ne $Architecture) {
        throw "Cold start requires native $Platform/$Architecture PowerShell."
    }
    if ($IsMacOS -and -not (Test-Path -LiteralPath '/usr/sbin/lsof' -PathType Leaf)) {
        throw 'Mac cold start requires lsof to observe the loaded image.'
    }
    if ($ContentProbeRequested -and $TargetType -ne 'Game') { throw 'The content probe is Game-only.' }
    if ($PackagedContentProbePhase -and -not $PackagedContentProbeRunId) {
        throw 'PackagedContentProbePhase requires PackagedContentProbeRunId.'
    }
    if ($PackagedContentProbeRunId) {
        if (-not $PackagedContentProbePhase) {
            throw 'PackagedContentProbeRunId requires PackagedContentProbePhase.'
        }
        if ($PackagedContentProbeRunId -cnotmatch '\A[0-9a-f]{32}\z' -or
            $PackagedContentProbeRunId -cmatch '\A0{32}\z') {
            throw 'PackagedContentProbeRunId must be 32 lowercase hex digits and nonzero.'
        }
        $ContentProbeReceipt = Join-Path $UserDirectory "Saved/Rureal/PackagedContentProbe/$($PackagedContentProbeRunId.ToUpperInvariant()).txt"
        $Arguments += " -RurealPackagedContentProbe=$PackagedContentProbeRunId"
        $Report.launchArguments = $Arguments
    }
    if ($PSCmdlet.ParameterSetName -eq 'PackageReport') {
        $ReportFile = Get-Item -LiteralPath $PackageReport -Force
        if ($ReportFile -isnot [IO.FileInfo] -or $ReportFile.Length -eq 0 -or
            ($ReportFile.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Expected a nonempty regular Cook/Package report: $PackageReport"
        }
        $ReportBytes = [IO.File]::ReadAllBytes($ReportFile.FullName)
        $Sha256 = [Security.Cryptography.SHA256]::Create()
        try {
            $Report.packageReportSha256 = [BitConverter]::ToString($Sha256.ComputeHash($ReportBytes)).Replace('-', '').ToLowerInvariant()
        } finally {
            $Sha256.Dispose()
        }
        $Package = [Text.Encoding]::UTF8.GetString($ReportBytes).TrimStart([char] 0xFEFF) |
            ConvertFrom-Json -AsHashtable
        if ($Package -isnot [System.Collections.IDictionary] -or 'Passed' -cne $Package.cookPackage -or
            $null -eq $Package.uatExitCode -or 0 -ne $Package.uatExitCode -or
            $Spec.target -cne $Package.target -or $Spec.targetType -cne $Package.targetType -or
            $Spec.platform -cne $Package.platform -or $Spec.architecture -cne $Package.architecture -or
            $Spec.targetTriple -cne $Package.targetTriple -or $Module -cne $Package.module -or
            $Configuration -cne $Package.configuration) {
            throw "Expected a passing Cook/Package report for $($Spec.key)."
        }
        if ($ArchiveDirectory -cne $Package.archiveDirectory) {
            throw "The package report must identify its adjacent archive at $ArchiveDirectory."
        }
        foreach ($Digest in @('executableSha256', 'manifestSha256', 'librarySha256')) {
            if ($Package[$Digest] -isnot [string] -or $Package[$Digest] -cnotmatch '\A[0-9a-f]{64}\z') {
                throw "The package report must contain a valid $Digest. Use -ArchiveDirectory for older reports."
            }
        }
        if ($Package.pakInventory -isnot [array] -or $Package.pakInventory.Count -eq 0) {
            throw 'The package report must contain a nonempty pakInventory array. Use -ArchiveDirectory for older reports.'
        }
        if ($Package.Contains('ioStoreInventory') -and $Package.ioStoreInventory -isnot [array]) {
            throw 'The package report ioStoreInventory must be an array.'
        }
    }
    $Source = Get-RurealReleaseArchiveLayout $ArchiveDirectory $Spec
    $null = Get-RurealReleaseFile $Source.executable
    $PaksDirectory = Join-Path $Source.project 'Content/Paks'
    if (-not (Test-Path -LiteralPath $PaksDirectory -PathType Container)) {
        throw "Packaged content directory not found: $PaksDirectory"
    }

    Copy-ArchiveTree $ArchiveDirectory $WorkingArchive (Join-Path $Source.project 'Saved')
    $Layout = Get-RurealReleaseArchiveLayout $WorkingArchive $Spec
    $GameDirectory = $Layout.project
    $Executable = $Layout.executable
    $ProjectSavedDirectory = Join-Path $GameDirectory 'Saved'
    $EntryProbe = Join-Path $ProjectSavedDirectory 'RurealLoadProbe.txt'
    if (Test-Path -LiteralPath $ProjectSavedDirectory) {
        throw "The copied project Saved path must not exist before launch: $ProjectSavedDirectory"
    }
    if (Test-Path -LiteralPath $UserDirectory) {
        throw "The Unreal user directory must not exist before launch: $UserDirectory"
    }
    $Deployment = Get-RurealReleaseDeployment $GameDirectory $Spec -Archive
    $LibraryPath = $Deployment.library
    $Report.manifestIdentity = $Deployment.manifestIdentity
    $Report.manifest = [IO.Path]::GetRelativePath($OutputDirectory, $Deployment.manifest)
    $Report.manifestSha256 = $Deployment.manifestSha256
    $Report.library = [IO.Path]::GetRelativePath($OutputDirectory, $LibraryPath)
    $Report.librarySha256 = $Deployment.librarySha256
    $Report.executable = [IO.Path]::GetRelativePath($OutputDirectory, $Executable)
    $Report.executableSha256 = Get-RurealReleaseDigest $Executable

    if ($PSCmdlet.ParameterSetName -eq 'PackageReport') {
        foreach ($Artifact in @('executable', 'manifest', 'library')) {
            $CopiedPath = Join-Path $OutputDirectory $Report[$Artifact]
            $RelativePath = [IO.Path]::GetRelativePath($WorkingArchive, $CopiedPath)
            $SourcePath = Join-Path $ArchiveDirectory $RelativePath
            $PackagePath = [IO.Path]::GetRelativePath($PackageDirectory, $SourcePath)
            if ($PackagePath -cne $Package[$Artifact]) {
                throw "The copied $Artifact path does not match the package report."
            }
        }
        if ($Report.manifestSha256 -cne $Package.manifestSha256 -or $Report.librarySha256 -cne $Package.librarySha256) {
            throw 'The copied manifest or DLL SHA-256 does not match the package report.'
        }
        if ($Report.executableSha256 -cne $Package.executableSha256) {
            throw 'The copied executable SHA-256 does not match the package report.'
        }

        # Derive the inventory from the launch copy. Report paths are never used to open files.
        $CopiedPaksDirectory = Join-Path $GameDirectory 'Content/Paks'
        $InventoryExtensions = [ordered] @{ pakInventory = @('.pak'); ioStoreInventory = @('.utoc', '.ucas') }
        $ContentFiles = @(Get-ChildItem -LiteralPath $CopiedPaksDirectory -File -Force -Recurse)
        foreach ($Inventory in $InventoryExtensions.Keys) {
            [string[]] $Paths = @($ContentFiles | Where-Object Extension -In $InventoryExtensions[$Inventory] |
                ForEach-Object { [IO.Path]::GetRelativePath($WorkingArchive, $_.FullName).Replace('\', '/') })
            if (-not $Package.Contains($Inventory)) {
                if ($Paths.Count -ne 0) {
                    throw 'The copied archive contains IoStore files but the package report has no ioStoreInventory. Recollect Cook/Package evidence or use -ArchiveDirectory for unlinked startup.'
                }
                continue
            }
            $ExpectedEntries = $Package[$Inventory]
            if ($Paths.Count -ne $ExpectedEntries.Count) {
                throw "The copied $Inventory has $($Paths.Count) files; the package report lists $($ExpectedEntries.Count)."
            }
            [Array]::Sort($Paths, [StringComparer]::Ordinal)
            $Report[$Inventory] = @(
                for ($Index = 0; $Index -lt $Paths.Count; $Index++) {
                    $Path = $Paths[$Index]
                    $Expected = $ExpectedEntries[$Index]
                    if ($Expected -isnot [System.Collections.IDictionary] -or $Expected.path -isnot [string] -or
                        $Expected.sha256 -isnot [string] -or $Expected.sha256 -cnotmatch '\A[0-9a-f]{64}\z') {
                        throw "Invalid package report $Inventory entry at index $Index."
                    }
                    if ($Path -cne $Expected.path) {
                        throw "The copied $Inventory path '$Path' does not match the reported path '$($Expected.path)'."
                    }
                    $File = Get-Item -LiteralPath (Join-Path $WorkingArchive $Path) -Force
                    if ($File.Length -eq 0) {
                        throw "The copied content container is empty: $Path"
                    }
                    $Digest = (Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
                    if ($Digest -cne $Expected.sha256) {
                        throw "The copied content container SHA-256 does not match the package report: $Path"
                    }
                    [ordered] @{ path = $Path; sha256 = $Digest }
                }
            )
        }
        $Report.packageReportVerified = $true
    }

    $ContentProbePass = switch ($PackagedContentProbePhase) {
        'baseline' { 'PASS: baseline checked KeepTable/KeepKey, OldTable/ChangeKey, KeepMap and OldMap' }
        'rename' { 'PASS: rename checked KeepTable/KeepKey, NewTable/ChangeKey, KeepMap and NewMap; retired Old fixture lookups missed' }
        'delete' { 'PASS: delete checked KeepTable/KeepKey and KeepMap; retired Old and New fixture lookups missed' }
    }
    # Bypass the archive bootstrapper so the observed PID is the actual Game process.
    $StartInfo = [Diagnostics.ProcessStartInfo]::new($Executable, $Arguments)
    $StartInfo.WorkingDirectory = Split-Path -Parent $Executable
    $StartInfo.UseShellExecute = $false
    $Report.coldStart = 'Failed'
    if ($ContentProbeReceipt) {
        $Report.contentProbe = 'Failed'
    }
    $Clock = [Diagnostics.Stopwatch]::StartNew()
    $Process = [Diagnostics.Process]::Start($StartInfo)
    $Report.processId = $Process.Id
    $ModuleReadError = $null
    do {
        $Process.Refresh()
        if ($Process.HasExited) {
            throw "Game exited with code $($Process.ExitCode) before startup was verified."
        }
        $Entry = Read-Probe $EntryProbe
        $Startup = Read-Probe $StartupProbe
        if ($ContentProbeReceipt) {
            $ProbeText = Read-Probe $ContentProbeReceipt
            # The probe writes one line and may be observed mid-write; require the newline.
            if ($ProbeText -cmatch '\A(?<line>.+?)\r?\n\z') {
                $ProbeLine = $Matches['line']
                if ($ProbeLine -cne $ContentProbePass) {
                    throw "The packaged content probe reported: $ProbeLine"
                }
                $Report.contentProbe = 'Passed'
            }
        }
        if ($Startup -match '(?m)^script classes: pending=\d+ failed=[1-9]\d*\b') {
            throw 'The host startup receipt reports failed script class registration.'
        }
        # pending is the number attempted in that batch, not the remaining queue length.
        if ($Entry -cmatch ('\Aentry crate=' + $EscapedModule + ' version=\S+ engine=5\.8\.\S+\r?\n\z') -and
            $Startup -cmatch '(?m)^engine-loop-init-complete\r?$' -and
            $Startup -cmatch ('(?m)^script classes: pending=[1-9]\d* failed=0 modules=1 \[' + $EscapedModule + '\]\r?$')) {
            try {
                $LoadedLibrary = Get-LoadedReleaseLibrary $Process $LibraryPath
                if ($LoadedLibrary -and -not $Process.HasExited) {
                    $Report.loadedLibraryPath = $LoadedLibrary
                    if (-not $ContentProbeReceipt -or $Report.contentProbe -eq 'Passed') {
                        $Report.coldStart = 'Passed'
                        break
                    }
                }
            } catch {
                $ModuleReadError = $_.Exception.Message
            }
        }
        Start-Sleep -Milliseconds 200
    } while ($Clock.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    if ($Report.coldStart -ne 'Passed') {
        $Reason = "Timed out after $TimeoutSeconds seconds without matching fresh receipts and the mapped library for $($Spec.key)."
        if ($ContentProbeReceipt -and $Report.contentProbe -ne 'Passed') {
            $Reason += " The packaged content probe receipt at $ContentProbeReceipt did not report the expected PASS line."
        }
        if ($ModuleReadError) { $Reason += " Process module inspection: $ModuleReadError" }
        throw $Reason
    }
} catch {
    $Report.reason = $_.Exception.Message
} finally {
    if ($null -ne $Process) {
        try {
            if (-not $Process.HasExited) {
                $Process.Kill()
                $Report.stoppedByRunner = $true
            }
            if (-not $Process.WaitForExit(5000)) {
                throw 'The launched Game process did not stop within five seconds.'
            }
            if (-not $Report.stoppedByRunner) {
                $Report.processExitCode = $Process.ExitCode
                if ($Process.ExitCode -ne 0 -and $Report.coldStart -eq 'Passed') {
                    $Report.coldStart = 'Failed'
                    $Report.reason = "Game exited with code $($Process.ExitCode) after startup was observed."
                }
            }
        } catch {
            $Report.coldStart = 'Failed'
            $Report.reason = (@($Report.reason, "Process cleanup: $($_.Exception.Message)") | Where-Object { $_ }) -join ' '
        } finally {
            $Process.Dispose()
        }
    }
    foreach ($Receipt in @{ entryProbe = $EntryProbe; hostStartup = $StartupProbe; gameLog = $LogPath; contentProbeReceipt = $ContentProbeReceipt }.GetEnumerator()) {
        if ($Receipt.Value -and (Test-Path -LiteralPath $Receipt.Value -PathType Leaf)) {
            $Report[$Receipt.Key] = [IO.Path]::GetRelativePath($OutputDirectory, $Receipt.Value)
        }
    }
    $Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding utf8
    Write-Host "Startup evidence: $ReportPath"
}

$Incomplete = @()
if ($Report.coldStart -ne 'Passed') {
    $Incomplete += "Cold start $($Report.coldStart): $($Report.reason)"
}
if ($Report.contentProbe -notin @('Passed', 'NotRun')) {
    $Incomplete += "Packaged content probe $($Report.contentProbe): $($Report.reason)"
}
if ($Incomplete.Count -gt 0) {
    throw "$($Incomplete -join ' ') See $ReportPath."
}
