#Requires -Version 7.0
<#
.SYNOPSIS
    Collects M5-05 UBT evidence for the RurealTemplate target matrix on UE 5.8.
.DESCRIPTION
    Pass EngineRoot as the Engine directory (the one containing Build/BatchFiles)
    and OutputDirectory as a new directory outside the fixture and engine. The
    runner observes project and plugin output roots before building, then builds
    the requested target types in Development and Shipping. It reports those
    rows explicitly, marks Client/Server/Mac/Linux/Arm64 as not run unless they
    were actually built, and records clean-input provenance. It does not clean
    the project and does not collect Cook, Package, or cold-start evidence. Use a
    clean fixture checkout when the observed roots must be empty.

    Platform and architecture are target identities, not host assumptions. The
    default is the certified Win64/x86_64 Editor+Game matrix; other values are
    recorded verbatim and are only a runnable scaffold until evidence exists.
.PARAMETER Platform
    UE platform passed to UBT. Defaults to Win64.
.PARAMETER Architecture
    UE architecture recorded in the report. Defaults to x86_64. The runner does
    not invent a UBT architecture argument; it records the target identity so a
    future platform port can pass it through.
.PARAMETER TargetTypes
    Target types to build. Defaults to Editor and Game. Client and Server are
    opt-in; the runner never turns a missing or failed build into Passed.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Project,
    [Parameter(Mandatory)] [string] $EngineRoot,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [string] $SourceRevision,
    [string] $Platform = 'Win64',
    [string] $Architecture = 'x86_64',
    [ValidateSet('Editor', 'Game', 'Client', 'Server')] [string[]] $TargetTypes = @('Editor', 'Game')
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')

function Get-TargetName([string] $ProjectName, [string] $TargetType) {
    switch ($TargetType) {
        'Editor' { return "${ProjectName}Editor" }
        'Game' { return $ProjectName }
        'Client' { return "${ProjectName}Client" }
        'Server' { return "${ProjectName}Server" }
        default { throw "Unsupported target type: $TargetType" }
    }
}

function Get-BuildRootState([string] $Name, [string] $Path) {
    $State = [ordered] @{
        name = $Name
        path = $Path
        exists = $false
        entryCount = 0
        clean = $true
        error = $null
    }
    try {
        if (-not (Test-Path -LiteralPath $Path)) {
            return $State
        }
        $Item = Get-Item -LiteralPath $Path -Force
        $State.exists = $true
        if ($Item -isnot [IO.DirectoryInfo]) {
            $State.entryCount = 1
            $State.clean = $false
            $State.error = 'Expected a directory.'
            return $State
        }
        # Count top-level entries only; never recurse into generated trees.
        $State.entryCount = @(Get-ChildItem -LiteralPath $Path -Force).Count
        $State.clean = $State.entryCount -eq 0
    } catch {
        $State.clean = $false
        $State.error = $_.Exception.Message
    }
    return $State
}

$Project = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Project)
$EngineRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($EngineRoot)
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
# A new directory keeps failed or blocked rows from inheriting logs from an earlier run.
$null = New-Item -ItemType Directory -Path $OutputDirectory

# Clean-input provenance is observed before any build and only at these roots.
$ProjectDirectory = Split-Path -Parent $Project
$ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project)
$PluginRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$BuildRoots = @()
foreach ($Relative in @('Intermediate', 'Binaries')) {
    $BuildRoots += Get-BuildRootState "project.$Relative" (Join-Path $ProjectDirectory $Relative)
}
if ($PluginRoot -and (Test-Path -LiteralPath (Join-Path $PluginRoot 'Rureal.uplugin') -PathType Leaf)) {
    foreach ($Relative in @('Intermediate', 'Binaries')) {
        $BuildRoots += Get-BuildRootState "plugin.$Relative" (Join-Path $PluginRoot $Relative)
    }
}
$ObservedInputsClean = @($BuildRoots).Count -gt 0 -and @($BuildRoots | Where-Object { -not $_.clean }).Count -eq 0
$ObservedAt = [DateTime]::UtcNow.ToString('o')

$Build = Join-Path $EngineRoot 'Build/BatchFiles/Build.bat'
$VersionPath = Join-Path $EngineRoot 'Build/Build.version'
$EngineVersion = $null
$BlockedReason = $null
try {
    if (-not $IsWindows) {
        throw 'This release evidence runner requires a Windows host.'
    }
    if ($Platform -ne 'Win64' -or $Architecture -ne 'x86_64') {
        throw "This runner only executes the Win64/x86_64 UBT matrix; requested $Platform/$Architecture. Use Test-RurealTargetSupport.ps1 for other platforms."
    }
    if (-not (Test-Path -LiteralPath $Project -PathType Leaf)) {
        throw "Project file not found: $Project"
    }
    if (-not (Test-Path -LiteralPath $Build -PathType Leaf)) {
        throw "UBT launcher not found: $Build"
    }
    if ([string]::IsNullOrWhiteSpace($ProjectName)) {
        throw "Could not derive a target name from: $Project"
    }
    $EngineVersion = Get-Content -LiteralPath $VersionPath -Raw | ConvertFrom-Json
    if ($EngineVersion.MajorVersion -ne 5 -or $EngineVersion.MinorVersion -ne 8) {
        throw "Expected UE 5.8; see $VersionPath."
    }
} catch {
    $BlockedReason = $_.Exception.Message
}

$Targets = @(
    foreach ($TargetType in $TargetTypes) {
        [ordered] @{
            target = Get-TargetName $ProjectName $TargetType
            targetType = $TargetType
        }
    }
)
$Results = foreach ($TargetEntry in $Targets) {
    $Target = $TargetEntry.target
    $TargetType = $TargetEntry.targetType
    foreach ($Configuration in @('Development', 'Shipping')) {
        $LogName = "$Platform-$Target-$Configuration.log"
        $BuildArguments = @($Target, $Platform, $Configuration, "-Project=$Project", '-WaitMutex')
        $Result = [ordered] @{
            target = $Target
            targetType = $TargetType
            platform = $Platform
            architecture = $Architecture
            configuration = $Configuration
            buildArguments = $BuildArguments
            buildStatus = 'Blocked'
            exitCode = $null
            reason = $BlockedReason
            buildLog = $null
            buildLogSha256 = $null
            cookPackage = if ($TargetType -eq 'Game') { 'NotRun' } else { 'NotApplicable' }
            coldStart = 'NotRun'
        }

        if ($TargetType -eq 'Editor' -and $Configuration -eq 'Shipping') {
            $Result.buildStatus = 'Unsupported'
            $Result.reason = 'Unreal Engine does not support the Editor Shipping configuration.'
            $Result
            continue
        }

        if (-not $BlockedReason) {
            Write-Host "Building $Target $Platform $Configuration"
            $LogPath = Join-Path $OutputDirectory $LogName
            try {
                & $Build @BuildArguments 2>&1 | Tee-Object -FilePath $LogPath | Out-Host
                $Result.exitCode = $LASTEXITCODE
                if ($Result.exitCode -eq 0) {
                    $Result.buildStatus = 'Passed'
                } else {
                    $Result.buildStatus = 'Failed'
                    $Result.reason = "Build.bat exited with code $($Result.exitCode)."
                }
            } catch {
                $Result.buildStatus = 'Failed'
                $Result.reason = $_.Exception.Message
            }
            if (Test-Path -LiteralPath $LogPath -PathType Leaf) {
                $Result.buildLog = $LogName
                try {
                    $Result.buildLogSha256 = (Get-FileHash -LiteralPath $LogPath -Algorithm SHA256).Hash.ToLowerInvariant()
                } catch {
                    $Result.buildLogSha256 = $null
                }
            } elseif ($Result.buildStatus -eq 'Passed') {
                $Result.buildStatus = 'Failed'
                $Result.reason = 'Build.bat reported success, but no build log was captured.'
            }
        }
        $Result
    }
}

$AllPassed = @($Results).Count -gt 0 -and @($Results | Where-Object { $_.buildStatus -notin @('Passed', 'NotRun', 'Unsupported') }).Count -eq 0
$CleanBuildVerified = $ObservedInputsClean -and -not $BlockedReason -and $AllPassed
$Matrix = @(
    foreach ($Entry in $Results) {
        [ordered] @{
            targetType = $Entry.targetType
            platform = $Entry.platform
            architecture = $Entry.architecture
            configuration = $Entry.configuration
            target = $Entry.target
            status = $Entry.buildStatus
            reason = $Entry.reason
            evidence = $Entry.buildLog
            buildArguments = @($Entry.buildArguments)
            exitCode = $Entry.exitCode
            buildLogSha256 = $Entry.buildLogSha256
            sourceRevision = $SourceRevision
        }
    }
)

# The declaration stays the certification source of truth. This run can add
# evidence for a row, but it must not relabel an unexecuted row as Passed.
$Declaration = @(Get-RurealReleaseTargetMatrix)
$ExecutedKeys = @($Results | ForEach-Object {
    "$($_.platform)|$($_.architecture)|$($_.targetType)|$($_.configuration)"
})
$OutsideMatrix = @(
    foreach ($Row in $Declaration) {
        if ($ExecutedKeys -contains $Row.key) {
            continue
        }
        $Scope = if ($Row.dimension -eq 'TargetType') { $Row.targetType }
            elseif ($Row.dimension -eq 'Architecture') { 'Arm64' }
            else { $Row.platform }
        [ordered] @{
            scope = $Scope
            dimension = $Row.dimension
            platform = $Row.platform
            architecture = $Row.architecture
            targetType = $Row.targetType
            configuration = $Row.configuration
            status = $Row.status
            reason = $Row.reason
            evidence = $null
        }
    }
)

$Report = [ordered] @{
    project = $Project
    projectName = $ProjectName
    pluginRoot = $PluginRoot
    engineRoot = $EngineRoot
    buildLauncher = $Build
    engineVersion = $EngineVersion
    platform = $Platform
    architecture = $Architecture
    targetTypes = @($TargetTypes)
    sourceRevision = $SourceRevision
    cleanBuild = [ordered] @{
        inputsClean = $ObservedInputsClean
        verified = $CleanBuildVerified
        observedAtUtc = $ObservedAt
        roots = @($BuildRoots)
        note = 'Observes project and plugin Intermediate/Binaries state before building, top level only. The runner does not clean, and this does not cover Engine, DDC, Cook, Package, or runtime evidence.'
    }
    cleanBuildVerified = $CleanBuildVerified
    matrix = @($Matrix)
    targets = @($Results)
    targetMatrix = @($Declaration)
    outsideMatrix = @($OutsideMatrix)
}
$ReportPath = Join-Path $OutputDirectory 'release-evidence.json'
$Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding utf8
Write-Host "Release evidence: $ReportPath"

$Incomplete = @($Results | Where-Object { $_.buildStatus -notin @('Passed', 'NotRun', 'Unsupported') })
if ($Incomplete.Count -gt 0) {
    throw "$($Incomplete.Count) target build(s) failed or were blocked; see $ReportPath."
}
